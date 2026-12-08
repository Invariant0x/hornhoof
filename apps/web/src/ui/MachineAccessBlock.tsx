import { useEffect, useState, type ReactNode } from 'react';
import { api } from '../api';
import { useT, type Messages } from '../i18n';
import type { ComputerAccessView } from '../types';
import { Block, Rows } from './CardBlocks';
import { DecidedByNote } from './DecidedBy';

/* Words in the screen's language keep their order in a page drawn right to left. */
const Line = ({ className, children }: { className?: string; children: ReactNode }) => (
  <p className={className}>
    <bdi dir="ltr">{children}</bdi>
  </p>
);
const Words = ({ children }: { children: ReactNode }) => <bdi dir="ltr">{children}</bdi>;

type Action = 'open' | 'close';
type State = 'open' | 'full' | 'closed';

const stateOf = (view: ComputerAccessView): State => (view.open ? (view.scope === 'all_agents' ? 'full' : 'open') : 'closed');

/* The notes under the rows: why the computer is closed, what open access means for tasks, and what a Mac asks. */
function AccessNotes({ view, state }: { view: ComputerAccessView; state: State }) {
  const t = useT();
  const c = t.machines.computer;
  return <>
    {!view.open && <Line className="cb-note">{c.closedText}</Line>}
    {state === 'open' && view.employees.length > 0 && <Line className="cb-note">{c.forTasks}</Line>}
    {view.open && view.machine.os === 'darwin' && <Line className="cb-note">{t.window.computerMac}</Line>}
  </>;
}

/* What is behind the state: to whom the computer is open and with what rights, and the notes that go with it. */
function AccessFacts({ view, state }: { view: ComputerAccessView; state: State }) {
  const t = useT();
  const c = t.machines.computer;
  return <>
    <Rows rows={[
      ['state', c.state, <><span className={`status acc-${state}`}>{state === 'closed' ? c.closed : c.stateOpen}</span>{!view.reachable && <span className="muted"><Words>{c.offlineText}</Words></span>}</>],
      view.open && ['to', c.openTo, <Words>{state === 'full' ? c.forTeam : c.theOrchestrator}</Words>],
      view.open && ['rights', c.rights, <Words>{c.rightsFull}</Words>],
    ]} />
    <AccessNotes view={view} state={state} />
  </>;
}

const buttonWords = (t: Messages, view: ComputerAccessView, busy: Action | null): string => {
  if (busy) return busy === 'close' ? t.machines.computer.closing : t.machines.computer.opening;
  return view.open ? t.window.computerClose : t.machines.computer.reopen;
};

/* The owner's switch of a machine's computer access, kept as the server answered until the card's own read catches up. */
function useAccess(given: ComputerAccessView, onChanged: () => void) {
  const [answered, setAnswered] = useState<ComputerAccessView | null>(null);
  const [busy, setBusy] = useState<Action | null>(null);
  const [failed, setFailed] = useState<Action | null>(null);
  useEffect(() => setAnswered(null), [given]);
  const view = answered ?? given;
  async function change(next: Action) {
    setBusy(next);
    setFailed(null);
    try {
      setAnswered(await api.post<ComputerAccessView>(`/api/machines/${view.machine.id}/access/${next}`));
      onChanged();
    } catch {
      setFailed(next);
    } finally {
      setBusy(null);
    }
  }
  return { view, busy, failed, change };
}

/* The block's title: the machine's own access unless the card names another record's (#2162). */
const blockTitle = (t: Messages, title: string | undefined) => title ?? t.machines.access;

/* The Computer access block of a machine's Settings tab (#2223): its state, to whom it is open and with what rights, and
   the owner's button to close or open it in the title row. title: where one card shows the access of two records of one
   computer, the one that is not the machine's own (#2162). */
export function MachineAccessBlock({ view: given, onChanged, title }: { view: ComputerAccessView; onChanged(): void; title?: string }) {
  const t = useT();
  const c = t.machines.computer;
  const { view, busy, failed, change } = useAccess(given, onChanged);
  const may = view.open ? view.canClose : view.canOpen;
  const button = may && (
    <button className={view.open ? 'act' : 'btn'} type="button" disabled={busy !== null} onClick={() => void change(view.open ? 'close' : 'open')}>
      {buttonWords(t, view, busy)}
    </button>
  );
  return (
    <Block title={blockTitle(t, title)} actions={button || undefined}>
      <AccessFacts view={view} state={stateOf(view)} />
      {!view.open && !view.canOpen && <DecidedByNote by={{ kind: 'machine_owner', department: null }} />}
      {failed && (
        <div className="acc-failed" role="alert">
          <Line>{c.failed}</Line>
          <div className="entry-actions">
            <button className="act" type="button" onClick={() => void change(failed)}>{c.retry}</button>
          </div>
        </div>
      )}
    </Block>
  );
}
