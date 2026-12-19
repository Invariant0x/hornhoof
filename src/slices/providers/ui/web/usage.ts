import { useEffect, useMemo, useState } from "react";
import type { Connection, Directory, UsageLimits } from "@contract";
import { api } from "#api";
import { useLocale } from "#locale";

type Limits = NonNullable<Connection["limits"]>;
type Point = { percent: number; reset: number };
export type Meters = { window?: Point; week?: Point };
type Reading = { key: string; meters: Meters; groups: { name: string; meters: Meters }[] };

const PERIODS = [
  ["window", 300],
  ["week", 10080],
] as const;

// Plural forms: ru is [one, few, many]; en and pt-BR are [one, other].
const WORDS = {
  ru: { day: ["день", "дня", "дней"], hour: ["час", "часа", "часов"], minute: ["минута", "минуты", "минут"] },
  en: { day: ["day", "days"], hour: ["hour", "hours"], minute: ["minute", "minutes"] },
  pt: { day: ["dia", "dias"], hour: ["hora", "horas"], minute: ["minuto", "minutos"] },
};

export function withNoTelemetry(team: Directory): Directory {
  return { ...team, subscriptions: team.subscriptions.map(({ limits: _limits, ...record }) => record) };
}

/** Pure: seconds left to "3 дня 5 часов". At most two non-zero parts; under a minute is 1 minute. */
export function formatLeft(sec: number, language: string): string {
  const key = language.slice(0, 2).toLowerCase();
  const words = key === "ru" || key === "pt" ? WORDS[key] : WORDS.en;
  const rules = new Intl.PluralRules(language);
  const total = Math.max(1, Math.ceil(sec / 60));
  return ([
    ["day", Math.floor(total / 1440)],
    ["hour", Math.floor((total % 1440) / 60)],
    ["minute", total % 60],
  ] as const)
    .filter(([, n]) => n > 0)
    .slice(0, 2)
    .map(([unit, n]) => {
      const forms: readonly string[] = words[unit];
      const i = ["one", "few"].indexOf(rules.select(n));
      return `${n} ${forms[i < 0 ? forms.length - 1 : Math.min(i, forms.length - 1)]}`;
    })
    .join(" ");
}

function point(w: Record<string, unknown>, minutes: number, now: number): Point | undefined {
  const { percent, reset } = w;
  if (typeof percent !== "number" || !Number.isFinite(percent) || percent < 0 || percent > 100) return;
  // The reset must be a future whole second inside one period (plus the host's 2 minute skew).
  if (typeof reset !== "number" || !Number.isInteger(reset)) return;
  if (reset <= now || reset > now + minutes * 60 + 120) return;
  return { percent, reset };
}

/** Pure: raw host windows (UNIX seconds `now`) to validated per-period meters. Used for the total and for each group. */
export function readMeters(windows: unknown, now: number): Meters {
  const list = Array.isArray(windows) ? windows : [];
  const out: Meters = {};
  for (const [name, minutes] of PERIODS) {
    const same = list.filter(
      (w): w is Record<string, unknown> =>
        !!w && typeof w === "object" && (w as { minutes?: unknown }).minutes === minutes,
    );
    const points = same.map((w) => point(w, minutes, now));
    const first = points[0];
    // Repeated windows are accepted only when they agree exactly.
    if (first && points.every((p) => p?.percent === first.percent && p.reset === first.reset)) {
      out[name] = first;
    }
  }
  return out;
}

const has = (m: Meters) => !!(m.window || m.week);
const resets = (m: Meters) => PERIODS.flatMap(([n]) => m[n]?.reset ?? []);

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

const seconds = () => Math.floor(Date.now() / 1000);

function period(m: Meters, now: number, language: string): UsageLimits {
  const w = m.window && m.window.reset > now ? m.window : undefined;
  const k = m.week && m.week.reset > now ? m.week : undefined;
  return {
    ...(w && { window: w.percent, windowReset: formatLeft(w.reset - now, language) }),
    ...(k && { week: k.percent, weekReset: formatLeft(k.reset - now, language) }),
  };
}

function view(r: Reading, now: number, language: string): Limits | undefined {
  const groups = r.groups.flatMap((g) => {
    const l = period(g.meters, now, language);
    return l.window !== undefined || l.week !== undefined ? [{ name: g.name, ...l }] : [];
  });
  const limits: Limits = { ...period(r.meters, now, language), ...(groups.length > 0 && { groups }) };
  return limits.window !== undefined || limits.week !== undefined || groups.length > 0 ? limits : undefined;
}

/** `backend` maps an installation id to the base URL of its provider API (the host knows the machines). */
export function useUsage(team: Directory, enabled: boolean, backend: (machineId?: string) => string) {
  const { language } = useLocale();
  const [readings, store] = useState<Record<string, Reading>>({});
  const [stamp, refetch] = useState(0);
  const [, redraw] = useState(0);
  const sources = JSON.stringify(
    team.subscriptions.flatMap((s) =>
      s.enabled && s.profileId && s.machineId && team.machines.some((m) => m.id === s.machineId && m.online)
        ? [[s.id, s.profileId, s.machineId]]
        : [],
    ),
  );

  // The single render trigger: once a minute and on return to the screen. It never queries the provider.
  useEffect(() => {
    if (!enabled) return;
    const update = () => redraw((n) => n + 1);
    const back = () => {
      if (document.visibilityState === "visible") update();
    };
    const timer = setInterval(update, 60_000);
    document.addEventListener("visibilitychange", back);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", back);
    };
  }, [enabled]);

  // The provider is read on opening and when a window expires (stamp).
  useEffect(() => {
    if (!enabled) return;
    const c = new AbortController();
    const input = JSON.parse(sources) as [string, string, string][];
    async function read() {
      const values: Record<string, Reading> = {};
      // The provider CLI serialises status and login. A failed read must
      // never select a different account or block showing the roster.
      for (const [id, profile, machine] of input) {
        if (c.signal.aborted) return;
        try {
          const rates = await api<{ windows: unknown; groups?: unknown }>(backend(machine) + "/rates", {
            headers: { "X-Hornhoof-Profile": profile },
            signal: c.signal,
          });
          if (c.signal.aborted) return;
          const now = seconds();
          const meters = readMeters(rates?.windows, now);
          const groups = readGroups(rates?.groups, now);
          if (has(meters) || groups.length) {
            values[id] = { key: [id, profile, machine].join("\n"), meters, groups };
          }
        } catch {
          /* Unknown is different from zero utilization. */
        }
      }
      if (!c.signal.aborted) store(values);
    }
    void read();
    return () => c.abort();
  }, [enabled, sources, stamp]);

  // A reading is shown only for the exact subscription, profile and machine it came from.
  const keys = useMemo(
    () => new Map((JSON.parse(sources) as [string,string,string][]).map((s) => [s[0], s.join("\n")])),
    [sources],
  );
  const now = seconds();
  const shown: Record<string, Limits> = {};
  let next: number | undefined;
  for (const [id, key] of keys) {
    const r = readings[id];
    if (!enabled || r?.key !== key) continue;
    for (const t of [r.meters, ...r.groups.map((g) => g.meters)].flatMap(resets)) {
      next = Math.min(next ?? t, t);
    }
    const limits = view(r, now, language);
    if (limits) shown[id] = limits;
  }

  // One provider read when the earliest stored window ends; no polling otherwise.
  useEffect(() => {
    if (!enabled || next === undefined) return;
    const t = setTimeout(() => refetch((n) => n + 1), Math.max(next * 1000 - Date.now(), 0));
    return () => clearTimeout(t);
  }, [enabled, next]);

  return {
    ...team,
    subscriptions: team.subscriptions.map((s) => ({ ...s, limits: shown[s.id] })),
  };
}
