import { Fragment } from 'react';
import { defaultEffortOf, effortFor, effortsOf, modelNameOf, ORCHESTRATOR_EFFORT } from '@hornhoof/protocol';
import { useT } from '../i18n';
import type { AgentCardView, ProviderId } from '../types';

/* What an employee runs on: its model's id and name as people read it, the level its turns think at, and its program. */
export type ModelShown = { model?: string | null; modelName?: string | null; effort?: string | null; provider?: ProviderId | null };

/* The model in words, else its id, else the program's Default, then the level. Hornhoof names the level whenever it knows
   it, the Default's too; else it says the program picks it. */
export function modelWords(t: ReturnType<typeof useT>, m: ModelShown): string[] {
  const effort = m.effort ? t.agent.effortLine(t.agent.efforts[m.effort] ?? m.effort) : m.provider && t.agent.effortDefault;
  return [m.modelName || m.model || t.agent.default, effort].filter((part): part is string => !!part);
}

/* What an employee's card runs on now: the name its plan gives the model, and the level its turns are sent with, else the
   model's own. None while it has no plan. */
export function cardModel(card: AgentCardView): ModelShown | null {
  const sub = card.subscription;
  if (!sub) return null;
  const models = sub.models ?? [];
  const roleEffort = card.kind === 'orchestrator' ? ORCHESTRATOR_EFFORT : card.role?.effort;
  return {
    model: card.model,
    modelName: modelNameOf(models, card.model),
    provider: sub.provider,
    effort: effortFor(card.effort, effortsOf(models, card.model), roleEffort) ?? defaultEffortOf(sub.provider, models, card.model),
  };
}

/* The parts of a line one after another, each isolated in its own direction, so a model's name such as "Opus 5.5" and its
   effort keep their order and their numbers on a right to left page. */
export function Listed({ parts }: { parts: string[] }) {
  return (
    <>
      {parts.map((part, i) => (
        <Fragment key={i}>
          {i > 0 && ', '}
          <bdi>{part}</bdi>
        </Fragment>
      ))}
    </>
  );
}

/* One line of the model an employee runs on and how hard it thinks, alike on the map and on the cards of plans and
   machines. It wraps rather than cuts. */
export function ModelLine({ shown, className }: { shown: ModelShown; className?: string }) {
  const t = useT();
  return (
    <span className={className ? `model-line ${className}` : 'model-line'}>
      <Listed parts={modelWords(t, shown)} />
    </span>
  );
}
