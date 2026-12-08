import { limitsStale, limitState, UNKNOWN_WINDOW, type LimitGroup, type Limits, type PlanLimit } from '@hornhoof/protocol';
import type { Language, Messages } from '../i18n';
import { PROVIDER_NAMES } from '../providers';
import type { SubView } from '../types';
import { resetDurationAt } from './reset';
import { keepUnits } from './units';

/* A compatible API goes by the name it was given, as the address it answers at names no product. */
const keyName = (s: SubView) => s.provider === 'custom_api' ? s.label : PROVIDER_NAMES[s.provider];
export const subName = (t: Messages, s: SubView) => s.kind === 'api_key' ? t.subs.keyEnding(keyName(s), s.last4 ?? '') : PROVIDER_NAMES[s.provider];
/* The name the list and a card show, by the sign of how the connection is paid: a plan by its provider and tier, as Claude
   Max, though the machine tells the tier in small letters; a key by its provider and how the key ends. */
export const shortName = (t: Messages, s: SubView) => s.kind === 'api_key'
  ? t.subs.keyShort(keyName(s), s.last4 ?? '')
  : [PROVIDER_NAMES[s.provider], s.tier && s.tier.charAt(0).toUpperCase() + s.tier.slice(1)].filter(Boolean).join(' ');
export const MAIN_WINDOWS = ['five_hour', 'seven_day'];
/* Plans that sign in once in a terminal on one machine; Hornhoof then passes the sign-in to the owner's others. */
export const TERMINAL_SIGNIN = new Set(['claude', 'codex']);

/* When a window's share is the last one read rather than the current one, the time it was read: the reading is old, or
   the window started over since. Null while the share is current, or where the reading has no time. */
export function readBefore(s: Pick<SubView, 'limitsUpdatedAt'>, resetsAt: string | null, now: number): string | null {
  const at = s.limitsUpdatedAt;
  return at && (limitsStale(at, now) || (resetsAt !== null && Date.parse(resetsAt) <= now)) ? at : null;
}

/* Online or offline, else what only a person can do for it: connect a machine, sign in, or run its first setup. A limit
   the plan reached is no state of its own: its limit columns show it, and its card says until when its agents wait. */
export function stateOf(s: SubView) {
  if (s.status === 'waiting_machine') return 'waiting_machine';
  if (!s.online) return 'offline';
  return s.status;
}

export function windowUsage(s: SubView, name: string, now: number): number | null {
  if (s.kind === 'api_key') return null;
  const windows = limitState(s, now).group?.windows ?? s.limits?.windows;
  return windows?.find(w => w.name === name)?.utilization ?? null;
}

export function clock(language: Language, iso: string | null): string | null {
  if (!iso) return null;
  const at = new Date(iso);
  const today = at.toDateString() === new Date().toDateString();
  const parts: Intl.DateTimeFormatOptions = today ? { hour: '2-digit', minute: '2-digit' } : { weekday: 'short', hour: '2-digit', minute: '2-digit' };
  return new Intl.DateTimeFormat(language, parts).format(at);
}

/* Words about a plan's limit, under the name of the model group they are about where the plan keeps its limits by group. */
const ofGroup = (t: Messages, group: LimitGroup | null, words: string): string => (group ? t.subs.groupShare(group.name, words) : words);

/* Words about a plan's limit, with the exact time it ends for their tooltip. */
export type LimitWords = { words: string; title?: string };

/* A reset in the one form every screen says it, how long until it, its exact time in the tooltip of those words (#2339);
   the words alone where no time ahead is known. */
export function untilReset(t: Messages, language: Language, resetsAt: string | null, now: number, say: (left: string | null) => string): LimitWords {
  const left = resetDurationAt(t, resetsAt, now);
  return left ? { words: say(keepUnits(left)), title: clock(language, resetsAt)! } : { words: say(null) };
}

/* When Hornhoof tries a plan, or the group shown for it, again that refused a turn for its limit and said no time the limit
   starts over: a probe of Hornhoof's, never the provider's reset (#2149). None while a reset is known or nothing holds. */
export const probeOf = (limits: Limits | null, state: PlanLimit): string | null =>
  (state.reached && !state.resetsAt ? (state.group ?? limits)?.probeAt ?? null : null);

/* A limit that holds the employees, with when Hornhoof tries again where the provider said no time it ends. */
export type Holding = PlanLimit & { probeAt?: string | null };

/* Until when a limit holds the employees, under the name of the model group it is about: the provider's reset, or the next
   check where it said none. */
export function holdingWords(t: Messages, language: Language, limit: Holding, now: number): LimitWords {
  const reached = t.cards.limitUntil(null);
  const probe = limit.resetsAt ? null : limit.probeAt ?? null;
  const until = probe ? t.subs.probeIn : t.subs.resetsIn;
  return untilReset(t, language, probe ?? limit.resetsAt, now, left => ofGroup(t, limit.group, left ? t.subs.usedAndReset(reached, until(left)) : reached));
}

const MINUTE = 60_000;

/* How long ago a reading was taken, in the short words of a limit's cell: minutes, hours, then days. */
export function readingAge(t: Messages, at: string, now: number): string {
  const minutes = Math.max(1, Math.floor((now - Date.parse(at)) / MINUTE));
  if (minutes < 60) return t.subs.ago.minutes(minutes);
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? t.subs.ago.hours(hours) : t.subs.ago.days(Math.floor(hours / 24));
}

/* The full time of an old reading, for its tooltip. */
export function readingTime(t: Messages, language: Language, at: string): string {
  return t.subs.readAt(new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(at)));
}

const WINDOW_MINUTES: Record<string, number> = { five_hour: 300, one_day: 1440, seven_day: 10080 };
/* Windows named by words alone: a month, and one a provider refused a turn for without saying which, of no known length
   (#2149). */
const NAMED_WINDOWS = new Map<string, (t: Messages) => string>([['month', t => t.subs.month], [UNKNOWN_WINDOW, t => t.subs.unknownWindow]]);

/* A window's name in two parts: its number with its unit, which reads left to right as one piece in either direction, and
   the words after it, as ", Opus". A name with no number is all words. */
export function windowParts(t: Messages, name: string): [piece: string, words: string] {
  const named = NAMED_WINDOWS.get(name);
  if (named) return ['', named(t)];
  const model = /^seven_day_([a-z]+)$/.exec(name)?.[1];
  if (model) return [t.subs.days(7), `, ${model[0]!.toUpperCase()}${model.slice(1)}`];
  const minutes = WINDOW_MINUTES[name] ?? Number(/^(\d+)_minutes$/.exec(name)?.[1]);
  if (!minutes) return ['', name.replaceAll('_', ' ')];
  if (minutes % 1440 === 0) return [t.subs.days(minutes / 1440), ''];
  return [minutes % 60 === 0 ? t.subs.hours(minutes / 60) : t.subs.minutes(minutes), ''];
}

export const windowName = (t: Messages, name: string): string => windowParts(t, name).join('');
