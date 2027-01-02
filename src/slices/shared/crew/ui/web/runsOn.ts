import type { Member, ModelOption } from "@contract";
// The order of the levels and the officer's one: the server that runs the turns reads the same table.
import efforts from "../../contract/efforts.json";

/** What the agent's terminal tells of its work. */
export type Facts = { model?: string; effort?: string };
export type RunsOn = { model?: { id: string; name: string }; effort?: string; levels: readonly string[] };
/** Claude Code runs its models at medium unless told otherwise, as in V1 (CLAUDE_DEFAULT_EFFORT). */
const CLAUDE_EFFORT = "medium";

/** V1 rule: a person's pick stays while the model takes it. Else the role fits down to a level the model takes, else
 * its lowest. With no role level or no known levels nothing is named. */
export function effortFor(
  chosen: string | undefined,
  taken: readonly string[],
  roleEffort: string | undefined,
): string | undefined {
  if (chosen && (!taken.length || taken.includes(chosen))) return chosen;
  if (!roleEffort || !taken.length) return undefined;
  const ordered = efforts.order.filter((level) => taken.includes(level));
  const fitted = ordered.filter((level) => efforts.order.indexOf(level) <= efforts.order.indexOf(roleEffort));
  return fitted.at(-1) ?? ordered[0];
}

const fold = (value: string) => value.trim().toLowerCase();
/** The model a card names: the pick, else what the terminal tells, else a default the
 * catalog itself marks (Claude's, as in V1). A catalog entry is found by its id or its name. */
function modelOf(member: Member, models: readonly ModelOption[], facts?: Facts) {
  const picked = member.model && member.model !== "auto" ? member.model : undefined;
  const id = picked ?? (facts?.model || models.find((m) => m.default)?.id);
  const listed = id ? models.find((m) => m.id === id || fold(m.name) === fold(id)) : undefined;
  // The record names the model whether the list is there or not; a Claude id reads as the list would name it.
  const stored = id?.replace(/^claude-(opus|sonnet|haiku)$/, (_, m: string) => `Claude ${m.charAt(0).toUpperCase()}${m.slice(1)}`);
  return { listed, model: id ? { id: listed?.id ?? id, name: listed?.name ?? stored! } : undefined };
}

/** The effort: a pick the model takes, else what the terminal tells, else the V1 rule (the role's
 * level fitted to the model, Claude's own default). Nothing is invented for a model whose levels nobody knows. */
function effortOf(member: Member, levels: readonly string[], officer: boolean, provider?: string, facts?: Facts) {
  const chosen = member.effort && member.effort !== "auto" ? member.effort : undefined;
  if (chosen && (!levels.length || levels.includes(chosen))) return chosen;
  if (facts?.effort) return fold(facts.effort);
  if (!levels.length) return undefined;
  const fallback = provider === "Claude" && levels.includes(CLAUDE_EFFORT) ? CLAUDE_EFFORT : undefined;
  return effortFor(undefined, levels, officer ? efforts.officer : undefined) ?? fallback;
}

/** The concrete model and effort a card names for an agent. Never "automatic". */
export function runsOn(
  member: Member,
  provider?: string,
  models: readonly ModelOption[] = [],
  facts?: Facts,
  officer = false,
): RunsOn {
  const { listed, model } = modelOf(member, models, facts);
  const levels = listed?.efforts ?? [];
  const effort = effortOf(member, levels, officer, provider, facts);
  return { ...(model ? { model } : {}), ...(effort ? { effort } : {}), levels };
}
