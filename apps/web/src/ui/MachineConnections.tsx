import { useEffect, useId, useState } from 'react';
import { api } from '../api';
import { errorText, useLanguage, useT, type Messages } from '../i18n';
import type { ConnectionHistory, MachineDrop } from '../types';
import { dropFacts, lengthOf, sawOf } from './connection-details';
import { everyVisible } from '../guard';
import { formatTagOf } from '@hornhoof/protocol';
import { Block } from './CardBlocks';

/* A history kept for days changes little: half a minute, and at once when the machine goes or comes. */
const REFRESH_MS = 30_000;
const LISTED = 5;

type Health = keyof Messages['machines']['connection']['health'];
/* The look of each word: a machine away now reads as offline, as in the head of its card. */
const HEALTH_ROLES: Record<Health, string> = { stable: 'ready', drops: 'unsteady', away: 'offline' };

/* How the connection stands, in a word: away while its latest drop has not ended, drops while the last day had any. */
function healthOf(history: ConnectionHistory): Health {
  if (history.events[0]?.back === null) return 'away';
  return history.summary.drops > 0 ? 'drops' : 'stable';
}

/* The day in a sentence: nothing ever, a quiet day, or how many drops and why most often. */
function dayText(t: Messages, history: ConnectionHistory): string {
  const text = t.machines.connection;
  const { summary } = history;
  if (!history.events.length) return text.none;
  if (!summary.cause) return text.quiet;
  const cause = text.causes[summary.cause];
  const length = summary.averageMs === null ? null : lengthOf(t, summary.averageMs);
  return summary.drops === 1 ? text.one(length, cause) : text.many(summary.drops, length, cause);
}

const offText = (t: Messages, offlineMs: number | null): string =>
  offlineMs === null ? t.machines.connection.stillOff : t.machines.connection.offFor(lengthOf(t, offlineMs));

/* The codes, errors and what the machine itself saw of a drop: for whoever asks, never in the way of the rest. */
function technicalOf(t: Messages, event: MachineDrop): string[] {
  const facts = dropFacts(t, event);
  return [facts.length > 0 ? facts.join(', ') : null, sawOf(t, event)].filter((line): line is string => line !== null);
}

/* A drop as a row: when, then how long the machine was off and why in plain words; its technical lines when asked. */
function Drop({ event, technical }: { event: MachineDrop; technical: boolean }) {
  const t = useT();
  const { language } = useLanguage();
  const when = new Date(event.at).toLocaleString(formatTagOf(language), { dateStyle: 'medium', timeStyle: 'short' });
  const lines = technical ? technicalOf(t, event) : [];
  return (
    <li className={event.offlineMs === null ? 'away' : undefined}>
      <span className="mc-drop-when">{when}</span>
      <span className="mc-drop-what"><span className="mc-drop-off">{offText(t, event.offlineMs)}</span><span className="mc-drop-cause">{t.machines.connection.causes[event.cause]}</span></span>
      {lines.length > 0 && <div className="mc-tech">{lines.map(line => <span key={line}>{line}</span>)}</div>}
    </li>
  );
}

/* What of the drops a person asked to see: all of them rather than the latest, and their technical lines. */
type Shown = { all: boolean; technical: boolean };

/* The title row's buttons: every drop where there are more than the card lists, and the technical lines where any drop
   has them. */
function dropActions(t: Messages, events: MachineDrop[], list: string, shown: Shown, show: (next: Shown) => void) {
  const text = t.machines.connection;
  const more = events.length > LISTED;
  const detailed = events.some(event => technicalOf(t, event).length > 0);
  if (!more && !detailed) return undefined;
  return <>
    {more && <button className="act" type="button" aria-controls={list} aria-expanded={shown.all} onClick={() => show({ ...shown, all: !shown.all })}>{shown.all ? text.showFewer : text.showAll(events.length)}</button>}
    {detailed && <button className="act" type="button" aria-controls={list} aria-expanded={shown.technical} onClick={() => show({ ...shown, technical: !shown.technical })}>{shown.technical ? text.hideDetails : text.showDetails}</button>}
  </>;
}

/* The connection's story: the last day in a sentence, then its drops, if it had any. */
function Story({ history, hostname, list, shown }: { history: ConnectionHistory; hostname: string; list: string; shown: Shown }) {
  const t = useT();
  const events = shown.all ? history.events : history.events.slice(0, LISTED);
  return <>
    <p className="cb-note cb-row">{dayText(t, history)}</p>
    {events.length > 0 && <ul id={list} className="mc-drops" aria-label={t.machines.connection.list(hostname)}>{events.map(event => <Drop key={event.at} event={event} technical={shown.technical} />)}</ul>}
  </>;
}

/* The history of the machine's connection, read again every half a minute and when the machine goes or comes. */
function useHistory(id: string, online: boolean) {
  const [history, setHistory] = useState<ConnectionHistory | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  useEffect(() => {
    let live = true;
    const load = async () => {
      try {
        const next = await api.get<ConnectionHistory>(`/api/machines/${id}/connections`);
        if (!live) return;
        setHistory(next);
        setFailure(null);
      } catch (err) {
        if (live) setFailure(err);
      }
    };
    void load();
    const stop = everyVisible(() => void load(), REFRESH_MS);
    return () => {
      live = false;
      stop();
    };
  }, [id, online]);
  return { history, failure };
}

function HealthMark({ history }: { history: ConnectionHistory }) {
  const t = useT();
  const health = healthOf(history);
  return <span className={`status ${HEALTH_ROLES[health]}`}>{t.machines.connection.health[health]}</span>;
}

/* How a machine's connection to the server has been holding, as the block of its Connection tab (#2223): whether it holds
   in the title, then why it dropped and for how long. */
export function MachineConnections({ id, hostname, online }: { id: string; hostname: string; online: boolean }) {
  const t = useT();
  const list = useId();
  const { history, failure } = useHistory(id, online);
  const [shown, setShown] = useState<Shown>({ all: false, technical: false });
  return (
    <Block wide title={t.cards.tabs.connections} status={history && <HealthMark history={history} />} actions={history ? dropActions(t, history.events, list, shown, setShown) : undefined}>
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
      {!history && failure === null && <p className="cb-note cb-row">{t.common.loading}</p>}
      {history && <Story history={history} hostname={hostname} list={list} shown={shown} />}
    </Block>
  );
}
