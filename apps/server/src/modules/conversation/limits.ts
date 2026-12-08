import { currentLimits, limitsForModel, modelGroup, UNKNOWN_WINDOW, type Failure, type LimitGroup, type Limits } from '@hornhoof/protocol';
import type { Ctx } from '../../app.js';
/* A time still to come, or none. */
const ahead = (at: string | null | undefined, now: number): string | null => (at && Date.parse(at) > now ? at : null);

/* When the plan's limit starts over, while the plan is at it: the latest reset of a full window still to come, else the
   probe Hornhoof set for a refusal that said no time (#2149). A plan at its limit that says neither holds nothing, so its
   turns go out and fail as before rather than wait forever. */
export function limitUntil(limits: Limits | null, updatedAt: string | Date | null, now = Date.now()): string | null {
  const current = currentLimits(limits, updatedAt, now);
  if (current?.status !== 'rejected') return null;
  const resets = current.windows.filter(w => (w.utilization === null || w.utilization >= 1) && w.resetsAt).map(w => w.resetsAt!);
  return resets.length ? resets.reduce((a, b) => (Date.parse(a) >= Date.parse(b) ? a : b)) : ahead(current.probeAt, now);
}

/* Until when the plan is at its limit for turns on this model: by the limits of the model's group where the plan keeps them
   by group, else of the plan as a whole, whose fullest window speaks for every model. */
export const modelLimitUntil = (plan: { limits: Limits | null; limitsUpdatedAt: Date | null }, model: string | null, now = Date.now()): string | null =>
  limitUntil(limitsForModel(plan.limits, model), plan.limitsUpdatedAt, now);

/* Whether the time a plan holds turns on this model until is a probe of Hornhoof's, not a reset its provider said: the
   provider refused it and said no time it starts over (#2149). */
export function limitIsProbe(plan: { limits: Limits | null; limitsUpdatedAt: Date | null }, model: string | null, now = Date.now()): boolean {
  const until = modelLimitUntil(plan, model, now);
  return until !== null && until === limitsForModel(plan.limits, model)?.probeAt;
}

/* When a window of the plan that used the share set for task turns starts over: the latest such reset still to come. */
export function budgetUntil(limits: Limits | null, budget: number | null, updatedAt: string | Date | null, now = Date.now()): string | null {
  if (budget === null || budget >= 100) return null;
  const resets = (currentLimits(limits, updatedAt, now)?.windows ?? []).filter(w => w.utilization !== null && w.utilization * 100 >= budget && w.resetsAt).map(w => w.resetsAt!);
  return resets.length ? resets.reduce((a, b) => (Date.parse(a) >= Date.parse(b) ? a : b)) : null;
}

/* What a program prints at the end of its output when the plan refuses a turn for its usage limit: Kimi's 429 and its
   APIProviderQuotaExhaustedError, Codex's "hit your usage limit", Claude's "5-hour limit reached". */
export const REFUSED = /\b429\b[^\n]*\b(?:(?:usage|rate) limit|quota)|\bAPIProviderQuotaExhaustedError\b|(?:reached|hit) your (?:[\w-]+ )?usage limit|usage limit reached|\b\d+-hour limit reached/i;
/* A program that names no time is tried again after this, and held again if the plan still refuses: a probe, no reset. */
export const LIMIT_PROBE_MS = 15 * 60_000;
export const UNIT_MS: Record<string, number> = { d: 86_400_000, h: 3_600_000, m: 60_000, s: 1000 };

export function againIn(text: string, now: number): string | null {
  const said = /try again in ([^.\n]*)/i.exec(text);
  let ms = 0;
  for (const [, n, unit] of said?.[1]?.matchAll(/(\d+)\s*([dhms])[a-z]*/gi) ?? []) ms += Number(n) * UNIT_MS[unit!.toLowerCase()]!;
  return ms ? new Date(now + ms).toISOString() : null;
}

type Window = Limits['windows'][number];

type Part = { status: Limits['status']; windows: Window[]; probeAt?: string };

/* A part of the plan's limits with the window full until then, in place of the one it had of that name. With no reset
   it waits for the probe: a reset the provider said ends the probe of a part. */
function fullWindow<T extends Part>(part: T, full: Window, probeAt: string | null): T {
  const { probeAt: before, ...rest } = part;
  const probe = probeAt ?? (full.resetsAt ? null : (before ?? null));
  return { ...rest, status: 'rejected', windows: [...part.windows.filter(w => w.name !== full.name), full], ...(probe ? { probeAt: probe } : {}) } as T;
}

/* The programs whose refusal that names no window keeps it unknown and waits for a probe, apart from a reset: Codex
   (#2149). The others keep the five hours their refusals have always filled. */
const KEEPS_UNKNOWN = new Set(['codex']);

/* The window a refusal names: the week or the five hours where its words say so, else one of unknown length, or the five
   hours on a program that keeps no unknown window. */
function refusedWindow(end: string, unknown: boolean): string {
  if (/\b(?:weekly|7-day|seven-day)\b/i.test(end)) return 'seven_day';
  return unknown && !/\b(?:5|five)[- ]hour\b/i.test(end) ? UNKNOWN_WINDOW : 'five_hour';
}

/* What the node read of a refusal from the provider's own answer, beside its words. */
export type RefusalSaid = Pick<Failure, 'window' | 'resetsAt'>;
/* said: what the node read of it; provider: the program of the plan, whose refusals it reads. */
export type RefusalOf = { said?: RefusalSaid | null; provider?: string | null };

/* Until when a refused window is full: the reset the provider's answer gave, else the time its words give, else the reset
   said before while it is still ahead; none, when nothing says, and the plan waits for a probe. */
function refusedUntil(end: string, known: string | null | undefined, said: RefusalSaid | null | undefined, now: number): string | null {
  if (said?.resetsAt) return ahead(said.resetsAt, now);
  return againIn(end, now) ?? ahead(known, now);
}

/* Whether the plan's program fills a window of unknown length for a refusal that names none. */
const keepsUnknown = (of: RefusalOf): boolean => KEEPS_UNKNOWN.has(of.provider ?? '');

/* The window a refusal fills: the one the node read from the provider's answer, else the one its words name. */
const refusedName = (end: string, of: RefusalOf): string => of.said?.window ?? refusedWindow(end, keepsUnknown(of));

/* The window a refusal fills, full until it starts over, and the probe the plan waits for where nothing says when: a window
   of unknown length waits for a probe apart from its reset, another fills the five hours until then, as before. */
function refusedFill(name: string, until: string | null, unknown: boolean, now: number): { full: Window; probe: string | null } {
  const later = until ? null : new Date(now + LIMIT_PROBE_MS).toISOString();
  return { full: { name, utilization: 1, resetsAt: until ?? (unknown ? null : later) }, probe: unknown ? later : null };
}

/* The plan's limits as a whole, none yet where it told none. */
const wholePlan = (limits: Limits | null): Limits => ({ ...limits, status: limits?.status ?? 'allowed', windows: limits?.windows ?? [] });

/* The plan's limits once a turn ended on a refusal for its usage limit, or null when it did not: the window the provider's
   answer or the refusal's words name is full until the reset the provider said, the time the program gives, or the reset
   the plan said before. With none, a Codex plan fills a window of unknown length and waits for a probe a quarter of an hour
   on, apart from any reset; another program's fills the five hours until then, as before. A turn on a model of a known
   group fills that group's window, and the plan's, which speaks for its fullest group; the other groups keep theirs. */
export function refusedLimits(output: string, limits: Limits | null, now = Date.now(), usageLimit = false, model: string | null = null, of: RefusalOf = {}): Limits | null {
  const end = output.slice(-1500);
  if (!usageLimit && !REFUSED.test(end)) return null;
  const plan = wholePlan(limits);
  const name = refusedName(end, of);
  const group: LimitGroup | null = modelGroup(plan.groups, model);
  const known = (group ?? plan).windows.find(w => w.name === name)?.resetsAt;
  const { full, probe } = refusedFill(name, refusedUntil(end, known, of.said, now), keepsUnknown(of), now);
  if (!group) return fullWindow(plan, full, probe);
  return { ...fullWindow(plan, laterOf(plan.windows.find(w => w.name === name), full), probe), groups: plan.groups!.map(g => (g === group ? fullWindow(g, full, probe) : g)) };
}

/* The plan's window speaks for its fullest group: one already full until later than the group's stays as it is. */
function laterOf(known: Window | undefined, full: Window): Window {
  const fullUntil = known && (known.utilization ?? 0) >= 1 && known.resetsAt ? Date.parse(known.resetsAt) : 0;
  return fullUntil > (full.resetsAt ? Date.parse(full.resetsAt) : 0) ? known! : full;
}

/* Wakes the agent's line once its plan's limit starts over. */
export const resets = new WeakMap<Ctx, Map<string, { at: string; timer: NodeJS.Timeout }>>();

/* Until when the share set for tasks holds this employee's turns back on that model, by the limits of the model's group
   where the plan keeps them by group: every employee's, heads' as much as workers', and none of the orchestrator's. */
export const shareUntil = (plan: { limits: Limits | null; limitsUpdatedAt: Date | null; budget: number | null }, kind: string, model: string): string | null =>
  kind === 'orchestrator' ? null : budgetUntil(limitsForModel(plan.limits, model), plan.budget, plan.limitsUpdatedAt);

/* Until when the plan holds this employee's turns back on that model: at its limit, or past the share set for tasks. A
   plan past its share is so for every employee, so it is no fallback for any of them either. */
export function heldUntil(plan: { limits: Limits | null; limitsUpdatedAt: Date | null; budget: number | null }, kind: string, model: string): string | null {
  return modelLimitUntil(plan, model) ?? shareUntil(plan, kind, model);
}
