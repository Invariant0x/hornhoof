import type { Member, ModelOption } from "@contract";

/** What the providers slice tells of a work: each value with its source (F46 v2: cli, cli-cached, setting). Kept
 * structural, so the older sources (protocol, journal, status-line) fit too. */
export type Facts = { model?: string; effort?: string; modelSource?: string; effortSource?: string };
/** What the CLI itself said of the session, and when: now (its line is live) or before (cached from the last one). */
export type Said = { model?: string; effort?: string; when?: "now" | "before" };
export type RunsOn = { model?: { id: string; name: string }; effort?: string; levels: readonly string[]; said: Said };
const EFFORT_ORDER = ["low", "medium", "high", "xhigh", "max", "ultra"];
/** The first officer thinks hard, as in V1 (ORCHESTRATOR_EFFORT). */
const OFFICER_EFFORT = "xhigh";
/** Claude Code runs its models at medium unless told otherwise, as in V1 (CLAUDE_DEFAULT_EFFORT). */
const CLAUDE_EFFORT = "medium";
/** What a CLI said itself, now or before; anything else is the setting it was given. */
const SAID = new Set(["cli", "cli-cached", "protocol", "journal", "status-line"]);

/** V1 rule: a person's pick stays while the model takes it. Else the role fits down to a level the model takes, else
 * its lowest. With no role level or no known levels nothing is named. */
export function effortFor(
  chosen: string | undefined,
  efforts: readonly string[],
  roleEffort: string | undefined,
): string | undefined {
  if (chosen && (!efforts.length || efforts.includes(chosen))) return chosen;
  if (!roleEffort || !efforts.length) return undefined;
  const ordered = EFFORT_ORDER.filter((level) => efforts.includes(level));
  const fitted = ordered.filter((level) => EFFORT_ORDER.indexOf(level) <= EFFORT_ORDER.indexOf(roleEffort));
  return fitted.at(-1) ?? ordered[0];
}

const fold = (value: string) => value.trim().toLowerCase();
const saidOf = (value: string | undefined, source: string | undefined) => (value && SAID.has(source ?? "") ? value : undefined);
/** A value the providers slice gave without the CLI saying it: the setting the work was started with. */
const settingOf = (value: string | undefined, source: string | undefined) => (value && (!source || source === "setting") ? value : undefined);

/** What the CLI said, now or before; empty while it has said nothing. A setting is never the session's. */
export function saidBy(facts?: Facts, models: readonly ModelOption[] = []): Said {
  const model = saidOf(facts?.model, facts?.modelSource);
  const effort = saidOf(facts?.effort, facts?.effortSource);
  if (!model && !effort) return {};
  const sources = [model && facts?.modelSource, effort && facts?.effortSource].filter(Boolean);
  const name = model && (models.find((m) => m.id === model || fold(m.name) === fold(model))?.name ?? model);
  return {
    ...(name ? { model: name } : {}),
    ...(effort ? { effort: fold(effort) } : {}),
    when: sources.every((source) => source === "cli-cached") ? "before" : "now",
  };
}

/** The model a card names: the pick, else what the CLI said, else the setting it was given, else a default the
 * catalog itself marks (Claude's, as in V1). A catalog entry is found by its id or its name. */
function modelOf(member: Member, models: readonly ModelOption[], facts?: Facts) {
  const picked = member.model && member.model !== "auto" ? member.model : undefined;
  const id =
    picked ??
    saidOf(facts?.model, facts?.modelSource) ??
    settingOf(facts?.model, facts?.modelSource) ??
    models.find((m) => m.default)?.id;
  const listed = id ? models.find((m) => m.id === id || fold(m.name) === fold(id)) : undefined;
  // The record names the model whether the list is there or not; a Claude id reads as the list would name it.
  const stored = id?.replace(/^claude-(opus|sonnet|haiku)$/, (_, m: string) => `Claude ${m.charAt(0).toUpperCase()}${m.slice(1)}`);
  return { listed, model: id ? { id: listed?.id ?? id, name: listed?.name ?? stored! } : undefined };
}

/** The effort: a pick the model takes, else what the CLI said, else the setting given, else the V1 rule (the role's
 * level fitted to the model, Claude's own default). Nothing is invented for a model whose levels nobody knows. */
function effortOf(member: Member, levels: readonly string[], officer: boolean, provider?: string, facts?: Facts) {
  const chosen = member.effort && member.effort !== "auto" ? member.effort : undefined;
  if (chosen && (!levels.length || levels.includes(chosen))) return chosen;
  const told = saidOf(facts?.effort, facts?.effortSource) ?? settingOf(facts?.effort, facts?.effortSource);
  if (told) return fold(told);
  if (!levels.length) return undefined;
  const fallback = provider === "Claude" && levels.includes(CLAUDE_EFFORT) ? CLAUDE_EFFORT : undefined;
  return effortFor(undefined, levels, officer ? OFFICER_EFFORT : undefined) ?? fallback;
}

/** The concrete model and effort a card names for an agent, and what its CLI said. Never "automatic". */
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
  return { ...(model ? { model } : {}), ...(effort ? { effort } : {}), levels, said: saidBy(facts, models) };
}
