import { useEffect, useState } from "react";
import { History, Monitor } from "lucide-react";
import { Button, CommandBox, LogList, Notice, Switch } from "#controls";
import { useCopy, useLocale } from "#locale";
import { api, pollVisible } from "#api";
import { words } from "./copy";
import { commands, type Installation } from "./commands";
import css from "./access.module.css";

const endpoint = "/api/shared/computer-access";
type State = "off" | "asked" | "on";
type Computers = { computers: { machine: string; state: State; late: boolean }[]; version: string; instance?: string | null };

type Taken = { at: number; agent: string; command: string; ended?: string };

export function Commands({ log }: { log: Taken[] }) {
  const t = useCopy(words);
  if (!log.length) return <p>{t.none}</p>;
  // The ship's own reasons are said in the card's language; an exit code stands as it is.
  const lines = log.map((l) => ({ who: l.agent, what: l.ended ? `${l.command} · ${t.ended[l.ended] ?? l.ended}` : l.command, at: l.at }));
  return <LogList lines={lines} />;
}

/** The record of one computer, folded until asked for. */
function Record({ machine }: { machine: string }) {
  const t = useCopy(words);
  const [open, setOpen] = useState(false);
  const [log, setLog] = useState<Taken[]>();
  useEffect(() => {
    if (!open) return;
    return pollVisible(3000, async (signal) => {
      try {
        const said = await api<{ log: Taken[] }>(`${endpoint}/log?machine=${machine}`, { signal });
        if (!signal.aborted) setLog(said.log);
      } catch {
        // The last lines stay; the next look tries again.
      }
    });
  }, [machine, open]);
  return (
    <>
      <Button variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
        <History aria-hidden />
        {t.log}
      </Button>
      {open && log && <Commands log={log} />}
    </>
  );
}

function Command({ system, line }: { system: string; line: string }) {
  const t = useCopy(words);
  const [failed, setFailed] = useState(false);
  return (
    <div>
      <span>{system}</span>
      <CommandBox line={line} label={system} copyLabel={t.copy} onResult={(ok) => setFailed(!ok)} />
      <Notice error>{failed ? t.manual : null}</Notice>
    </div>
  );
}

/** What to run where the computer did not answer. */
function Run({ lines }: { lines: { system: string; line: string }[] }) {
  const t = useCopy(words);
  if (!lines.length) return null;
  return (
    <div className={css.run}>
      <p>{t.run}</p>
      {lines.map(({ system, line }) => <Command key={system} system={system} line={line} />)}
    </div>
  );
}

function Late({ machine, installation, version, instance }: { machine: string; installation: () => Promise<Installation>; version: string; instance: string }) {
  const [said, setSaid] = useState<Installation>();
  useEffect(() => {
    void installation().then(setSaid, () => {});
  }, []);
  return said ? <Run lines={commands(machine, said, version, instance)} /> : null;
}

export function Row({ state, failed, busy, onFlip }: { state: State; failed?: boolean; busy?: boolean; onFlip: () => void }) {
  const t = useCopy(words);
  return (
    <div className={css.row}>
      <Switch checked={state !== "off"} disabled={busy} icon={<Monitor aria-hidden />} onClick={onFlip}>
        {t.title}
      </Switch>
      {state === "asked" && <span role="status">{t.connecting}</span>}
      <Notice error>{failed ? t.failed : null}</Notice>
    </div>
  );
}

/** The switch on the card of one computer; `machine` is empty for the ship's own. */
export default function AccessSwitch({ machine, installation }: { machine: string; installation: () => Promise<Installation> }) {
  const { language } = useLocale();
  const [state, setState] = useState<State>();
  const [late, setLate] = useState(false);
  const [release, setRelease] = useState("");
  const [instance, setInstance] = useState("");
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [version, setVersion] = useState(0);
  useEffect(() => pollVisible(3000, async (signal) => {
    try {
      const { computers, version: said, instance: named } = await api<Computers>(endpoint, { signal });
      if (signal.aborted) return;
      setRelease(said);
      setInstance(named ?? "");
      const mine = computers.find((c) => c.machine === machine);
      // None: the switch of this computer is another's.
      setState(mine?.state);
      setLate(!!mine?.late);
    } catch {
      // The last state stays; the next look tries again.
    }
  }), [machine, version]);
  if (!state) return null;
  async function flip() {
    setBusy(true);
    setFailed(false);
    try {
      await api(endpoint, { method: "POST", body: JSON.stringify({ machine, on: state === "off", lang: language }) });
    } catch {
      setFailed(true);
    }
    setVersion((v) => v + 1);
    setBusy(false);
  }
  return (
    <div className={css.access}>
      <Row state={state} failed={failed} busy={busy} onFlip={() => void flip()} />
      {state === "asked" && late && <Late machine={machine} installation={installation} version={release} instance={instance} />}
      <Record machine={machine} />
    </div>
  );
}
