import { useEffect, useRef, useState } from "react";
import { LoaderCircle, Plus, Unlink } from "lucide-react";
import type { MachinesProps } from "@contract";
import { Button, CommandBox, ConfirmInline, Field, Notice, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import { ApiError, keepSame, left, pollVisible } from "#api";
import {
  fleet,
  fleetCode,
  machinesOf,
  resourcesOf,
  type OnResources,
  issueCode,
  revokeMachine,
  type Fleet,
} from "./client";
import { copy } from "./copy";
import {
  SHARE_DEFAULT,
  canRevoke,
  joinCommand,
  parseShare,
  type FleetMachine,
} from "./model";
import css from "./machines.module.css";

type Message = keyof typeof copy.en;
type Issued = Awaited<ReturnType<typeof issueCode>>;
type Props = MachinesProps & {
  detailId?: string;
  /** The computer has been put out. */
  onRevoked?: (machine: string) => unknown;
  onResources?: OnResources;
  installerOrigin?: string;
  ensureAddress?: () => Promise<unknown>;
};

function errorFor(e: unknown): Message {
  if (!(e instanceof ApiError)) return "failed";
  switch (e.status) {
    case 400:
      return "invalid";
    case 403:
      return "denied";
    case 409:
      return "conflict";
    case 429:
      return "limit";
    case 503:
      return "storage";
    default:
      return "failed";
  }
}

function CodeTerm({ until }: { until: number }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  // A code holds for a day: the time alone would not tell today's end from tomorrow's.
  const expiry = new Date(until * 1000).toLocaleString(language, {
    day: "numeric",
    month: "long",
    hour: "2-digit",
    minute: "2-digit",
  });
  return (
    <p>
      {t.codeNow}{" "}
      <strong>
        {t.expires} {expiry}
      </strong>
    </p>
  );
}

function lineFor(issued: Issued, cpu: string, ram: string, windows: boolean) {
  // The signed LAN listener only accepts machine traffic. It cannot serve a shell script.
  if (!issued.origin.startsWith("https://") || (issued.fingerprint && !issued.installer)) return;
  const installer = issued.installer || issued.origin;
  return joinCommand(issued.origin, issued.server, issued.code, parseShare(cpu), parseShare(ram), issued.fingerprint, windows, installer);
}

type AddProps = {
  cpu: string;
  ram: string;
  setCpu: (value: string) => void;
  setRam: (value: string) => void;
  issued: Issued | undefined;
  retry: () => void;
  warning?: Message;
  busy: boolean;
  windows: boolean;
  setWindows: (value: boolean) => void;
  copied: boolean;
  copyCommand: (line: string) => void;
};

function CommandField({ cpu, ram, issued, windows, busy, copied, warning, retry }: AddProps) {
  const t = useCopy(copy);
  const line = issued && lineFor(issued, cpu, ram, windows);
  const copyLabel = copied ? t.copied : t.copy;
  if (!line || busy) {
    const badShare = issued && (!parseShare(cpu) || !parseShare(ram));
    return (
      <CommandBox busy={busy} label={t.commandLabel} copyLabel={copyLabel}>
        {busy ? (
          <span className={css.feedback} role="status">
            <LoaderCircle aria-hidden /> {t.preparing}
          </span>
        ) : badShare ? (
          <span className={css.feedback}>{t.invalid}</span>
        ) : (
          <div className={css.feedback}>
            <span role="alert">{warning === "limit" || warning === "denied" ? t[warning] : t.noInstaller}</span>
            <Button onClick={retry}>{t.retry}</Button>
          </div>
        )}
      </CommandBox>
    );
  }
  return (
    <>
      <CommandBox line={line} label={t.commandLabel} copyLabel={copyLabel} copied={copied} />
      {warning === "manual" && <Notice error>{t.manual}</Notice>}
      {copied ? (
        <span className={css.feedback} role="status">
          <LoaderCircle aria-hidden /> {t.waiting}
        </span>
      ) : issued && <CodeTerm until={issued.expiresAt} />}
    </>
  );
}

/** Adding a machine: the shares, the code, how long it holds and the command. */
function AddPanel(props: AddProps) {
  const t = useCopy(copy);
  const { cpu, ram, issued, windows } = props;
  return (
    <form
      className={css.body}
      onSubmit={(e) => {
        e.preventDefault();
        const line = issued && lineFor(issued, cpu, ram, windows);
        if (line && !props.busy) props.copyCommand(line);
      }}
    >
      <p>{t.addHint}</p>
      <div className={css.row}>
        <Field
          label={t.cpuShare}
          inputMode="numeric"
          disabled={props.busy}
          autoComplete="off"
          maxLength={3}
          value={cpu}
          onChange={(e) => props.setCpu(e.target.value)}
        />
        <Field
          label={t.ramShare}
          inputMode="numeric"
          disabled={props.busy}
          autoComplete="off"
          maxLength={3}
          value={ram}
          onChange={(e) => props.setRam(e.target.value)}
        />
        <div className={css.system}>
          <Select
            aria-label={t.system}
            value={props.windows ? "windows" : "sh"}
            disabled={props.busy}
            onChange={(value) => props.setWindows(value === "windows")}
            options={[{ value: "sh", label: "macOS / Linux" }, { value: "windows", label: "Windows" }]}
          />
        </div>
      </div>
      <p>{t.shareHint}</p>
      <CommandField {...props} />
    </form>
  );
}

function useFleet() {
  const [data, setData] = useState<Fleet>();
  const [error, setError] = useState<Message>();
  const [version, refresh] = useState(0);
  useEffect(() => pollVisible(2000, async (signal) => {
    try {
      const next = await fleet(signal);
      if (signal.aborted) return;
      setData(keepSame<Fleet | undefined>(next));
      setError(undefined);
    } catch {
      if (!left(signal)) setError("unavailable");
    }
  }), [version]);
  return { data, error, refresh: () => refresh((v) => v + 1) };
}

function MachineCard(props: {
  machine: FleetMachine;
  busy: boolean;
  revoke: () => void;
}) {
  const { machine, busy, revoke } = props;
  const t = useCopy(copy);
  if (!canRevoke(machine)) return null;
  return (
    <div className={css.footer}>
      <div className={css.row}>
        <ConfirmInline confirm={t.confirm} busy={busy} onConfirm={revoke}>
          {(ask) => (
            <Button disabled={busy} onClick={ask}>
              <Unlink />
              {t.revokeMachine}
            </Button>
          )}
        </ConfirmInline>
      </div>
    </div>
  );
}

export default function View({ detailId, onChange, onRevoked, onResources, installerOrigin, ensureAddress }: Props) {
  const t = useCopy(copy);
  const [adding, setAdding] = useState(false);
  const mine = useFleet();
  const [cpu, setCpu] = useState(String(SHARE_DEFAULT));
  const [ram, setRam] = useState(String(SHARE_DEFAULT));
  const [issued, setIssued] = useState<Issued>();
  const [windows, setWindows] = useState(false);
  const [copied, setCopied] = useState(false);
  const [warning, setWarning] = useState<Message>();
  /** Why there is no address to build the command on, in the words of whoever takes it. */
  const [refused, refuse] = useState<string>();
  const [busy, setBusy] = useState(false);
  const left = useRef(false);
  useEffect(() => {
    left.current = false;
    return () => { left.current = true; };
  }, []);

  const list = mine.data;
  useEffect(() => {
    if (list) onChange?.(machinesOf(list));
  }, [list, onChange]);
  useEffect(() => {
    if (list) onResources?.(resourcesOf(list));
  }, [list, onResources]);

  // Start only after the POST has returned. A previous empty code cannot dismiss a new command.
  useEffect(() => {
    if (!issued || !adding) return;
    return pollVisible(2000, async (signal) => {
      const current = await fleetCode(signal).catch(() => undefined);
      if (signal.aborted || !current || current.expiresAt === issued.expiresAt) return;
      setIssued(undefined);
      setCopied(false);
      setWarning(undefined);
      setAdding(false);
    });
  }, [issued, adding]);
  const alert = mine.error ?? warning;

  function toggle() {
    setAdding(!adding);
    setWarning(undefined);
    refuse(undefined);
    setCopied(false);
    if (adding) return;
    prepareCommand(issued);
  }
  function prepareCommand(shown?: Issued) {
    setIssued(undefined);
    void run(async () => {
      // A command that was already copied stays good; one that a computer has used while the panel was closed does not come back.
      if (shown && lineFor(shown, cpu, ram, windows) && (await fleetCode()).expiresAt === shown.expiresAt) return setIssued(shown);
      try {
        await ensureAddress?.();
      } catch (e) {
        // The ship has no address yet, and this person may not open one.
        if (e instanceof ApiError && e.status === 403) return refuse(e.message);
        throw e;
      }
      // The address may take a minute. A code issued for a screen already left would cancel the one on the new screen.
      if (left.current) return;
      const current = await issueCode();
      setIssued(installerOrigin ? { ...current, installer: installerOrigin } : current);
    });
  }
  async function run(action: () => Promise<void>) {
    setBusy(true);
    setWarning(undefined);
    setCopied(false);
    try {
      await action();
    } catch (e) {
      setWarning(errorFor(e));
    } finally {
      setBusy(false);
    }
  }
  async function copyCommand(line: string) {
    try {
      await navigator.clipboard.writeText(line);
      setCopied(true);
      setWarning(undefined);
    } catch {
      setCopied(false);
      setWarning("manual");
    }
  }
  if (detailId) {
    const machine = list?.machines.find((m) => m.id === detailId);
    if (!machine && !(alert && !list)) return null;
    const revoke = () => void run(() => revokeMachine(detailId).then(async () => void (await onRevoked?.(detailId))).finally(mine.refresh));
    return (
      <section className={css.panel}>
        {machine && <MachineCard machine={machine} busy={busy} revoke={revoke} />}
        <Notice error>{alert ? t[alert] : null}</Notice>
      </section>
    );
  }
  return (
    <section className={css.panel} aria-label={t.devices}>
      <div className={css.row}>
        <Button variant={adding ? "primary" : "secondary"} aria-expanded={adding} disabled={busy} onClick={toggle}>
          <Plus />
          {t.add}
        </Button>
      </div>
      {adding && !refused && (
        <AddPanel
          cpu={cpu}
          ram={ram}
          setCpu={(value) => { setCpu(value); setCopied(false); }}
          setRam={(value) => { setRam(value); setCopied(false); }}
          issued={issued}
          retry={() => prepareCommand()}
          warning={warning}
          busy={busy}
          copied={copied}
          windows={windows}
          setWindows={(value) => { setWindows(value); setCopied(false); }}
          copyCommand={copyCommand}
        />
      )}
      {(!adding || refused) && <Notice error>{refused ?? (alert ? t[alert] : null)}</Notice>}
    </section>
  );
}
