import { useEffect, useMemo, useState } from "react";
import type { Connection, Directory, UsageLimits } from "@contract";
import { api, apiCode, bounded } from "#api";
import { useLocale } from "#locale";

type Limits = NonNullable<Connection["limits"]>;
// No `reset`: the CLI tells none for a window nobody has used since its last reset. The server counts it too.
type Point = { percent: number; reset?: number; minutes: number };
export type Meters = { window?: Point; week?: Point };
/** The windows and groups as the server answered them, `spent` while the provider refuses by limit: the threshold counts these, not the meters drawn. */
type Figures = { windows?: unknown; groups?: unknown; spent?: boolean };
type Data = { meters: Meters; groups: { name: string; meters: Meters }[]; raw: Figures };
type Reading = Data & { key: string; failed: boolean; signedOut: boolean; noUsage: boolean; blank: boolean; freshUntil: number; behind: boolean };
// `status`: "refreshing" (the last figures, a new read is running), "kept" (the last figures, the read failed),
// "signed_out" (the service no longer accepts this sign-in), "no_usage" (the sign-in is fine, but its token cannot
// read the usage page; the figures come with an agent's first answer).
type Rates = Figures & { available?: boolean; status?: string };
/** How soon the server is asked again for the figures it is reading now. */
const REFRESHING = 1500;
/** How long one read is waited for. */
const ANSWER = 90_000;

// The lengths a slot accepts, in minutes (when a slot has two, the more exhausted window is shown); the reset may lie up to `max` ahead. A month is 28 to 31 days:
// a provider may send its fixed 30 days or the real length, and the 1st of a long month is 31 days away.
type Span = { min: number; max: number };
const PERIODS: readonly (readonly ["window" | "week", readonly Span[]])[] = [
  ["window", [{ min: 300, max: 300 }, { min: 1440, max: 1440 }]],
  ["week", [{ min: 10080, max: 10080 }, { min: 40320, max: 44640 }]],
];

// Plural forms: ru is [one, few, many]; en and pt-BR are [one, other].
const WORDS = {
  ru: { day: ["день", "дня", "дней"], hour: ["час", "часа", "часов"], minute: ["минута", "минуты", "минут"] },
  en: { day: ["day", "days"], hour: ["hour", "hours"], minute: ["minute", "minutes"] },
  pt: { day: ["dia", "dias"], hour: ["hora", "horas"], minute: ["minuto", "minutos"] },
};

export function withNoTelemetry(team: Directory): Directory {
  return { ...team, subscriptions: team.subscriptions.map(({ limits: _limits, limitsState: _state, signIn: _signIn, ...record }) => record) };
}

function wordsFor(language: string) {
  const key = language.slice(0, 2).toLowerCase();
  return key === "ru" || key === "pt" ? WORDS[key] : WORDS.en;
}

/** The form of a counted word: ru is [one, few, many]; en and pt-BR are [one, other]. */
function counted(n: number, forms: readonly string[], language: string): string {
  const i = ["one", "few"].indexOf(new Intl.PluralRules(language).select(n));
  return forms[i < 0 ? forms.length - 1 : Math.min(i, forms.length - 1)] ?? "";
}

/** Pure: seconds left to words like "3 days 5 hr". At most two non-zero parts; under a minute is 1 minute. */
export function formatLeft(sec: number, language: string): string {
  const words = wordsFor(language);
  const total = Math.max(1, Math.ceil(sec / 60));
  return ([
    ["day", Math.floor(total / 1440)],
    ["hour", Math.floor((total % 1440) / 60)],
    ["minute", total % 60],
  ] as const)
    .filter(([, n]) => n > 0)
    .slice(0, 2)
    .map(([unit, n]) => `${n} ${counted(n, words[unit], language)}`)
    .join(" ");
}

function point(w: Record<string, unknown>, span: Span, now: number): Point | undefined {
  const { percent, reset, minutes } = w;
  if (typeof minutes !== "number" || !Number.isInteger(minutes) || minutes < span.min || minutes > span.max) return;
  if (typeof percent !== "number" || !Number.isFinite(percent) || percent < 0 || percent > 100) return;
  // A reset, when there is one, must be a future whole second inside one period (plus the host's 2 minute skew).
  if (reset === undefined || reset === null) return { percent, minutes };
  if (typeof reset !== "number" || !Number.isInteger(reset)) return;
  if (reset <= now || reset > now + span.max * 60 + 120) return;
  return { percent, reset, minutes };
}

/** Pure: raw host windows (UNIX seconds `now`) to validated per-period meters. Used for the total and for each group. */
export function readMeters(windows: unknown, now: number): Meters {
  const list = Array.isArray(windows) ? windows : [];
  const out: Meters = {};
  for (const [name, spans] of PERIODS) {
    const found: Point[] = [];
    for (const span of spans) {
      const same = list.filter((w): w is Record<string, unknown> => {
        const m = !!w && typeof w === "object" ? (w as { minutes?: unknown }).minutes : undefined;
        return typeof m === "number" && m >= span.min && m <= span.max;
      });
      const points = same.map((w) => point(w, span, now));
      const first = points[0];
      // Repeated windows are accepted only when they agree exactly.
      if (first && points.every((p) => p?.percent === first.percent && p.reset === first.reset && p.minutes === first.minutes)) {
        found.push(first);
      }
    }
    // One slot shows one window: the more exhausted one, so a nearly used-up daily or monthly limit is
    // not hidden behind a 5-hour or 7-day one; on a tie the shorter window.
    const shown = found.sort((a, b) => b.percent - a.percent || a.minutes - b.minutes)[0];
    if (shown) out[name] = shown;
  }
  return out;
}

const has = (m: Meters) => !!(m.window || m.week);
const points = (r: Data) => [r.meters, ...r.groups.map((g) => g.meters)].flatMap((m) =>
  PERIODS.flatMap(([n]) => m[n] ?? []),
);
/** A window whose reset has passed tells of the period before. */
const current = (p: Point, now: number) => p.reset === undefined || p.reset > now;

const HOUR_MARKS = { en: "hr", ru: "ч", pt: "h" } as const;

/** The name of a limit window by its length in the interface language: "5 hr", "7 dias". Under two days it is hours. */
export function periodLabel(minutes: number, language: string): string {
  if (minutes < 2880) {
    const key = language.slice(0, 2).toLowerCase();
    return `${Math.round(minutes / 60)} ${key === "ru" || key === "pt" ? HOUR_MARKS[key] : HOUR_MARKS.en}`;
  }
  const days = Math.round(minutes / 1440);
  return `${days} ${counted(days, wordsFor(language).day, language)}`;
}

function readGroups(raw: unknown, now: number): Reading["groups"] {
  const out: Reading["groups"] = [];
  for (const g of Array.isArray(raw) ? raw : []) {
    const name = typeof g?.name === "string" ? g.name.trim() : "";
    const meters = readMeters(g?.windows, now);
    // The first group of a name wins; a group without data is not shown.
    if (name && has(meters) && !out.some((x) => x.name === name)) out.push({ name, meters });
  }
  return out;
}

/** A window whose reset has passed tells of the period before; one with no readable reset counts. */
function fullest(windows: unknown, now: number): number | undefined {
  const percents = (Array.isArray(windows) ? windows : []).flatMap((w) =>
    typeof w?.percent === "number" && !(Number.isInteger(w.reset) && w.reset <= now) ? [w.percent as number] : [],
  );
  return percents.length ? Math.max(...percents) : undefined;
}

/**
 * Pure: the percent the project's threshold is held against, as the server counts it (`threshold.rs`, the cases are
 * in `tests/threshold_cases.json`). Of a grouped answer only the primary group counts: Gemini's for Antigravity,
 * else the first that has a figure. A refusal by limit is the whole of it. `undefined`: nothing is known.
 */
export function countedPercent({ windows, groups, spent }: Figures, antigravity: boolean, now: number): number | undefined {
  if (spent) return 100;
  if (!Array.isArray(groups) || !groups.length) return fullest(windows, now);
  if (antigravity) {
    const gemini = groups.find((g) => typeof g?.name === "string" && /\bgemini\b/i.test(g.name));
    return fullest(gemini?.windows, now);
  }
  for (const group of groups) {
    const percent = fullest(group?.windows, now);
    if (percent !== undefined) return percent;
  }
}

const seconds = () => Math.floor(Date.now() / 1000);

export function period(m: Meters, now: number, language: string): UsageLimits {
  const w = m.window && current(m.window, now) ? m.window : undefined;
  const k = m.week && current(m.week, now) ? m.week : undefined;
  const left = (p: Point) => (p.reset === undefined ? undefined : formatLeft(p.reset - now, language));
  const wLeft = w && left(w);
  const kLeft = k && left(k);
  return {
    ...(w && { window: w.percent, ...(wLeft && { windowReset: wLeft }), windowMinutes: w.minutes }),
    ...(k && { week: k.percent, ...(kLeft && { weekReset: kLeft }), weekMinutes: k.minutes }),
  };
}

function view(r: Reading, antigravity: boolean, now: number, language: string): Limits | undefined {
  const groups = r.groups.flatMap((g) => {
    const l = period(g.meters, now, language);
    return l.window !== undefined || l.week !== undefined ? [{ name: g.name, ...l }] : [];
  });
  const used = countedPercent(r.raw, antigravity, now);
  const limits: Limits = {
    ...period(r.meters, now, language),
    ...(groups.length > 0 && { groups }),
    ...(used !== undefined && { used }),
  };
  return Object.keys(limits).length ? limits : undefined;
}

/** `backend` maps an installation id to the base URL of its provider API (the host knows the machines).
    `all` off (nobody is at the figures) reads only the subscriptions with a threshold and their reserves, and says
    `behind`: the server then asks no question where a figure stands. A joined computer drops that word. */
export function useUsage(team: Directory, enabled: boolean, backend: (machineId?: string) => string, all = true) {
  const { language } = useLocale();
  const [readings, store] = useState<Record<string, Reading>>({});
  const [, redraw] = useState(0);
  const capped = team.subscriptions.filter((s) => (s.cap ?? 100) < 100);
  const sources = JSON.stringify(
    team.subscriptions.flatMap((s) =>
      (all || capped.some((c) => c.id === s.id || c.reserveId === s.id)) && s.enabled && s.profileId && s.machineId && team.machines.some((m) => m.id === s.machineId && m.online)
        ? [[s.id, s.profileId, s.machineId]]
        : [],
    ),
  );

  const active = useMemo(() => {
    if (!enabled) return [];
    const input = JSON.parse(sources) as [string, string, string][];
    return input.map(([id, profile, machine]) => ({ id, profile, machine, key: [id, profile, machine].join("\n") }));
  }, [enabled, sources, all]);

  useEffect(() => {
    if (!active.length) return;
    const controller = new AbortController();
    const { signal } = controller;
    // Each profile owns its refresh time. Slow CLI responses never block another subscription.
    const stop = active.map(({ id, profile, machine, key }) => {
      let last = readings[id]?.key === key ? readings[id] : undefined;
      // The person may be back from signing in again: an ended sign-in is re-read at once.
      // Nor is a reading nobody looked at kept from someone who now does.
      if (last?.signedOut || (all && last?.behind)) last = { ...last, freshUntil: 0 };
      let timer: ReturnType<typeof setTimeout> | undefined;
      let pending = false;
      let busyDelay = 250;
      async function refresh() {
        clearTimeout(timer);
        if (signal.aborted || document.visibilityState !== "visible" || pending) return;
        const delay = (last?.freshUntil ?? 0) - Date.now();
        if (delay > 0) {
          timer = setTimeout(refresh, delay);
          return;
        }
        pending = true;
        if (last) redraw((n) => n + 1);
        const rates = await api<Rates>(backend(machine) + (all ? "/rates" : "/rates?behind"), {
          headers: { "X-Hornhoof-Profile": profile },
          // Another computer may never answer.
          signal: bounded(signal, ANSWER),
        }).catch((error) => apiCode(error) === "busy" ? "busy" as const : undefined);
        if (signal.aborted) return;
        // The initial profile scan can briefly hold the provider lock. Keep the loader and retry this read only.
        if (rates === "busy" && busyDelay <= 4000) {
          pending = false;
          timer = setTimeout(refresh, busyDelay);
          busyDelay *= 2;
          return;
        }
        busyDelay = 250;
        const now = seconds();
        const answer = rates === "busy" ? undefined : rates;
        const signedOut = answer?.status === "signed_out";
        const refreshing = answer?.status === "refreshing";
        const noUsage = answer?.status === "no_usage";
        const data: Data = answer && answer.available !== false && !noUsage
          ? {
              meters: readMeters(answer.windows, now),
              groups: readGroups(answer.groups, now),
              raw: { windows: answer.windows, groups: answer.groups, spent: answer.spent },
            }
          : signedOut || !last
            ? { meters: {}, groups: [], raw: { spent: answer?.spent } }
            : { meters: last.meters, groups: last.groups, raw: { ...last.raw, spent: answer?.spent } };
        // Retry after a minute, or at a still-future reset. Never re-arm a past reset after a failure.
        const shownNow = points(data).filter((p) => current(p, now));
        const expires = shownNow.flatMap((p) => (p.reset === undefined ? [] : p.reset * 1000));
        const freshUntil = refreshing ? Date.now() : Math.min(Date.now() + 60_000, ...expires);
        const failed =
          !answer || answer.status === "kept" || (!noUsage && answer.available === false && shownNow.length > 0);
        // No figures and none on the way: there is nothing to wait for, now or while it is read again.
        const blank = !refreshing && !points(data).length;
        const reading = { ...data, key, freshUntil, failed, signedOut, noUsage, blank, behind: !all };
        last = reading;
        store((old) => ({ ...old, [id]: reading }));
        pending = false;
        timer = setTimeout(refresh, refreshing ? REFRESHING : freshUntil - Date.now());
      }
      void refresh();
      document.addEventListener("visibilitychange", refresh);
      return () => {
        clearTimeout(timer);
        document.removeEventListener("visibilitychange", refresh);
      };
    });
    return () => {
      controller.abort();
      stop.forEach((cancel) => cancel());
    };
  }, [active]);

  const now = seconds();
  const shown: Record<string, Limits> = {};
  const states: Record<string, Connection["limitsState"]> = {};
  for (const { id, key } of active) {
    const r = readings[id]?.key === key ? readings[id] : undefined;
    const antigravity = team.subscriptions.find((s) => s.id === id)?.provider === "Antigravity";
    const limits = r && view(r, antigravity, now, language);
    if (limits) shown[id] = limits;
    // An ended sign-in stays ended while it is read again: the list must not call it enabled for that moment.
    states[id] =
      r?.signedOut ? "signed-out"
      : !r || (r.freshUntil <= Date.now() && !r.blank) ? "loading"
      : r.failed && !r.blank ? "error"
      : r.noUsage && !limits ? "waiting"
      : undefined;
  }
  return {
    ...team,
    subscriptions: team.subscriptions.map((s) => ({ ...s, limits: shown[s.id], limitsState: states[s.id] })),
  };
}
