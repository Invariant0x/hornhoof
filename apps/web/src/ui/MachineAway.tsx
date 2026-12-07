import { useLanguage, useT } from '../i18n';
import type { CopyGaveUpCard, CopySchemaFailureCard, MachineAwayCard, MergeStuckCard } from '../types';
import { clock } from './subscription';

/* A machine with agents on it that went away, in words for the person who can switch it on. Nothing here waits for an answer:
   the card closes by itself when the machine is back, and one line says when. */
function Away({ card }: { card: MachineAwayCard }) {
  const t = useT();
  const { language } = useLanguage();
  const title = t.tasks.machineAway(card.hostname, card.owner?.name ?? null);
  const names = card.important.map(a => `${t.tasks.machineAwayKinds[a.kind]} ${a.name}`).join(', ');
  return (
    <section className="machine-away" aria-label={title}>
      <h3>{title}</h3>
      <p>{t.tasks.machineAwaySince(clock(language, card.since)!, card.agents)}</p>
      {names && <p>{t.tasks.machineAwayImportant(names)}</p>}
      <p>{t.tasks.machineAwayDo}</p>
    </section>
  );
}

function Back({ card }: { card: MachineAwayCard }) {
  const t = useT();
  const { language } = useLanguage();
  return <p className="muted">{t.tasks.machineBack(card.hostname, clock(language, card.back)!)}</p>;
}

export function MachineAway({ machines }: { machines: MachineAwayCard[] }) {
  return (
    <>
      {machines.map(card => (card.back ? <Back key={card.id} card={card} /> : <Away key={card.id} card={card} />))}
    </>
  );
}

export function CopySchemaFailure({ card }: { card: CopySchemaFailureCard }) {
  const t = useT();
  const { language } = useLanguage();
  const title = t.tasks.copySchemaFailure(card.hostname);
  const since = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(card.since));
  return (
    <section className="machine-away" aria-label={title}>
      <h3>{title}</h3>
      <p>{t.tasks.copySchemaFailureSince(card.attempt, since)}</p>
      <p>{t.tasks.copySchemaFailureDo}</p>
    </section>
  );
}

/* A copy of the company's data that its machine's keeper gave up or parked on an unreadable state file: why, since when, and what the person can do. */
function copyGaveUpBody(t: ReturnType<typeof useT>, card: CopyGaveUpCard, since: string): [string, string] {
  if (card.why === 'state') return [t.tasks.copyGaveUpStateSince(since), t.tasks.copyGaveUpStateDo];
  if (card.why === 'failed') return [t.tasks.copyGaveUpFailed(card.attempts, since), t.tasks.copyGaveUpDo];
  const pathLine = card.why === 'slow' ? t.tasks.copyGaveUpSlow(since) : t.tasks.copyGaveUpLate(since);
  return [pathLine, t.tasks.copyGaveUpPathDo];
}

function CopyGaveUp({ card }: { card: CopyGaveUpCard }) {
  const t = useT();
  const { language } = useLanguage();
  const title = card.why === 'state' ? t.tasks.copyGaveUpState(card.hostname) : t.tasks.copyGaveUp(card.hostname);
  const since = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(card.since));
  const [whyLine, doLine] = copyGaveUpBody(t, card, since);
  return (
    <section className="machine-away" aria-label={title}>
      <h3>{title}</h3>
      <p>{whyLine}</p>
      <p>{doLine}</p>
    </section>
  );
}

export function CopyGaveUps({ cards }: { cards: CopyGaveUpCard[] }) {
  return <>{cards.map(card => <CopyGaveUp key={card.id} card={card} />)}</>;
}

export function CopySchemaFailures({ cards }: { cards: CopySchemaFailureCard[] }) {
  return (
    <>
      {cards.map(card => <CopySchemaFailure key={card.id} card={card} />)}
    </>
  );
}

/* A merge that keeps the journal of the database from being pruned: which one, since when, what its last try said, and
   that Operations looks into it. Nothing here gives it up: only the CEO decides to lose what it brings back. */
function MergeStuck({ card }: { card: MergeStuckCard }) {
  const t = useT();
  const { language } = useLanguage();
  const title = t.tasks.mergeStuck(card.label);
  const since = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(card.since));
  return (
    <section className="machine-away" aria-label={title}>
      <h3>{title}</h3>
      <p>{t.tasks.mergeStuckSince(since, card.tries)}</p>
      {card.error && <p>{t.tasks.mergeStuckError(card.error)}</p>}
      <p>{t.tasks.mergeStuckDo}</p>
    </section>
  );
}

export function MergesStuck({ cards }: { cards: MergeStuckCard[] }) {
  return <>{cards.map(card => <MergeStuck key={card.id} card={card} />)}</>;
}
