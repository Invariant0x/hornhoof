import { useState } from 'react';
import { deptLabel, errorText, useLanguage, useT, type Messages } from '../i18n';
import { sawCard } from '../tasks';
import type { WaitCard } from '../types';
import { clock } from './subscription';

type CardWords = { title: string; text: string };

/* The words of a card about a turn, its release tag or what came of it; none for a card about a task. */
function turnWords(t: Messages, { about, turn, tag }: WaitCard): CardWords | null {
  if (!turn) return null;
  const words = t.tasks.cards;
  const department = turn.department ? deptLabel(t, turn.department) : null;
  if (about === 'release_tag' && tag) return { title: words.tagTitle, text: words.tag(tag.version, turn.number, tag.why, department) };
  if (about === 'turn_summary') return { title: words.summaryTitle(turn.number, department), text: words.summary(turn.number, turn.version, t.tracker.side.turns, department) };
  return null;
}

/* The words of a card about a task: a goal at risk, a task still open, or one that waits too long. */
function taskWords(t: Messages, card: WaitCard): CardWords {
  const words = t.tasks.cards, number = card.number ?? 0;
  if (card.about === 'goal_risk') return { title: words.goalTitle, text: words.goal(number) };
  if (card.about === 'final_review') return { title: words.stillOpenTitle, text: words.stillOpen(number) };
  return { title: words.lateTitle, text: words.late(number, card.kind ? words.waitsFor[card.kind] : null) };
}

/* What a card is called, and what it says in the person's language, from what Hornhoof kept of it. */
export function cardWords(t: Messages, card: WaitCard): CardWords {
  return turnWords(t, card) ?? taskWords(t, card);
}

/* One card: what it is about, when it came, the task it is on and that the person saw it. */
function Card({ card, onOpenTask, onSeen }: { card: WaitCard; onOpenTask: (id: string) => void; onSeen: () => void }) {
  const t = useT();
  const { language } = useLanguage();
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const { title, text } = cardWords(t, card);
  const seen = () => {
    setBusy(true);
    setFailure(null);
    sawCard(card.id).then(onSeen, err => setFailure(err)).finally(() => setBusy(false));
  };
  return (
    <section className={`wait-card ${card.about}`} aria-label={title}>
      <h3>{title}</h3>
      <p>{text}</p>
      <small className="muted">{clock(language, card.at)}</small>
      <div className="entry-actions">
        {card.taskId && <button className="btn small" type="button" onClick={() => onOpenTask(card.taskId!)}>{t.tasks.cards.open}</button>}
        <button className="btn small ghost" type="button" disabled={busy} onClick={seen}>{t.tasks.cards.seen}</button>
      </div>
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
    </section>
  );
}

/* The cards kept for the person, newest first. */
export function WaitCards({ cards, onOpenTask, onSeen }: { cards: WaitCard[]; onOpenTask: (id: string) => void; onSeen: () => void }) {
  return <>{cards.map(card => <Card key={card.id} card={card} onOpenTask={onOpenTask} onSeen={onSeen} />)}</>;
}
