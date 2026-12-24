import { useEffect, useRef, useState } from "react";
import { Check, Copy, LoaderCircle, Plus, Unlink } from "lucide-react";
import type { MachinesProps } from "@contract";
import { Button, Field, Notice, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import { ApiError } from "#api";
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
  usedLine,
  type FleetMachine,
} from "./model";
import css from "./machines.module.css";

type Message = keyof typeof copy.en;
type Issued = Awaited<ReturnType<typeof issueCode>>;
/** What the host knows and the screen does not: the names of agents and of people. */
type Props = MachinesProps & {
  detailId?: string;
  onResources?: OnResources;
  installerOrigin?: string;
  ensureAddress?: () => Promise<unknown>;
  agents?: { id: string; name: string }[];
  people?: { id: string; name: string }[];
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
      <div className={css.command} aria-busy={busy}>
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
      </div>
    );
  }
  return (
    <>
      <div className={css.command}>
        <textarea
          readOnly
          spellCheck={false}
          rows={3}
          aria-label={t.commandLabel}
          className={css.link}
          value={line}
          onFocus={(e) => e.currentTarget.select()}
        />
        <Button type="submit" variant="ghost" className={css.copy} aria-label={copyLabel} title={copyLabel}>
          {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
        </Button>
      </div>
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

/** Each endpoint has one request at a time. Returning to the tab refreshes immediately. */
function pollVisible(interval: number, read: (signal: AbortSignal) => Promise<void>) {
  let active: AbortController | undefined;
  function stop() {
    active?.abort();
    active = undefined;
  }
  async function update() {
    if (globalThis.document?.hidden) return stop();
    if (active) return;
    const request = new AbortController();
    active = request;
    try {
      await read(request.signal);
    } finally {
      if (active === request) active = undefined;
    }
  }
  void update();
  const timer = window.setInterval(update, interval);
  globalThis.document?.addEventListener("visibilitychange", update);
  return () => {
    stop();
    window.clearInterval(timer);
    globalThis.document?.removeEventListener("visibilitychange", update);
  };
}

function useFleet() {
  const [data, setData] = useState<Fleet>();
  const [error, setError] = useState<Message>();
  const [version, refresh] = useState(0);
  useEffect(() => pollVisible(2000, async (signal) => {
    try {
      const next = await fleet(signal);
      if (signal.aborted) return;
      setData((prior) => JSON.stringify(prior) === JSON.stringify(next) ? prior : next);
      setError(undefined);
    } catch {
      if (!signal.aborted) setError("unavailable");
    }
  }), [version]);
  return { data, error, refresh: () => refresh((v) => v + 1) };
}

function MachineCard(props: {
  machine: FleetMachine;
  busy: boolean;
  act: (action: () => Promise<void>, done: Message) => void;
}) {
  const { machine, busy, act } = props;
  const t = useCopy(copy);
  const [confirming, setConfirming] = useState(false);
  return (
    <div className={css.footer}>
      <span>{usedLine(t.taken, machine.used)}</span>
      {canRevoke(machine) &&
        (confirming ? (
          <div className={css.row}>
            <Button
              variant="danger"
              disabled={busy}
              onClick={() => act(() => revokeMachine(machine.id), "machineRevoked")}
            >
              {t.confirm}
            </Button>
            <Button variant="ghost" disabled={busy} onClick={() => setConfirming(false)}>
              {t.back}
            </Button>
          </div>
        ) : (
          <div className={css.row}>
            <Button disabled={busy} onClick={() => setConfirming(true)}>
              <Unlink />
              {t.revokeMachine}
            </Button>
          </div>
        ))}
    </div>
  );
}

export default function View({ detailId, onChange, onResources, installerOrigin, ensureAddress }: Props) {
  const t = useCopy(copy);
  const [adding, setAdding] = useState(false);
  const mine = useFleet();
  const [cpu, setCpu] = useState(String(SHARE_DEFAULT));
  const [ram, setRam] = useState(String(SHARE_DEFAULT));
  const [issued, setIssued] = useState<Issued>();
  const [windows, setWindows] = useState(false);
  const [notice, setNotice] = useState<Message>();
  const [warning, setWarning] = useState<Message>();
  const [busy, setBusy] = useState(false);
  const running = useRef(false);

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
      setNotice(undefined);
      setWarning(undefined);
      setAdding(false);
    });
  }, [issued, adding]);
  const alert = mine.error ?? warning;

  function toggle() {
    setAdding(!adding);
    setWarning(undefined);
    setNotice(undefined);
    if (adding) return;
    prepareCommand(issued);
  }
  function prepareCommand(shown?: Issued) {
    setIssued(undefined);
    void run(async () => {
      // A command that was already copied stays good; one that a computer has used while the panel was closed does not come back.
      if (shown && lineFor(shown, cpu, ram, windows) && (await fleetCode()).expiresAt === shown.expiresAt) return setIssued(shown);
      await ensureAddress?.();
      const current = await issueCode();
      setIssued(installerOrigin ? { ...current, installer: installerOrigin } : current);
    });
  }
  async function run(action: () => Promise<void>, done?: Message) {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setWarning(undefined);
    setNotice(undefined);
    try {
      await action();
      if (done) setNotice(done);
    } catch (e) {
      setWarning(errorFor(e));
    } finally {
      if (done === "machineRevoked") mine.refresh();
      running.current = false;
      setBusy(false);
    }
  }
  async function copyCommand(line: string) {
    try {
      await navigator.clipboard.writeText(line);
      setNotice("copied");
      setWarning(undefined);
    } catch {
      setNotice(undefined);
      setWarning("manual");
    }
  }
  if (detailId) {
    const machine = list?.machines.find((m) => m.id === detailId);
    if (!list || !machine) return null;
    return (
      <section className={css.panel}>
        <MachineCard machine={machine} busy={busy} act={(action, done) => void run(action, done)} />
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
      {adding && (
        <AddPanel
          cpu={cpu}
          ram={ram}
          setCpu={(value) => { setCpu(value); setNotice(undefined); }}
          setRam={(value) => { setRam(value); setNotice(undefined); }}
          issued={issued}
          retry={() => prepareCommand()}
          warning={warning}
          busy={busy}
          copied={notice === "copied"}
          windows={windows}
          setWindows={(value) => { setWindows(value); setNotice(undefined); }}
          copyCommand={copyCommand}
        />
      )}
      {!adding && (
        <>
          <Notice error>{alert ? t[alert] : null}</Notice>
          <Notice>{busy ? t.busy : notice && notice !== "copied" ? t[notice] : null}</Notice>
        </>
      )}
    </section>
  );
}
