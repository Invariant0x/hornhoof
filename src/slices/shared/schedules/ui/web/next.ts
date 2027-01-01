import { useCallback, useEffect, useState } from "react";
import { pollVisible } from "#api";
import { useCopy, useLocale, type Copy, type Language } from "#locale";
import { getSchedules, type SchedulesSnapshot } from "./client";

const EVERY_MS = 60_000;

const COPY: Copy<{ unread: string }> = {
  en: { unread: "timers not readable" },
  ru: { unread: "таймеры не прочитать" },
  "pt-BR": { unread: "timers sem leitura" },
};

/** For each member with a timer, of either kind, its nearest time; the date too when it is not today. */
export function timerLines(data: SchedulesSnapshot, language: Language, unread: string, now = Date.now()) {
  const nearest = new Map<string, number>();
  const take = (id: string, at: number) => nearest.set(id, Math.min(at, nearest.get(id) ?? at));
  for (const plan of data.plans) if (plan.enabled && !plan.holdReason) take(plan.agentId, plan.nextDueAtMs);
  for (const own of data.own ?? []) if (own.dueAt) take(own.agentId, own.dueAt * 1000);
  const lines: Record<string, string> = {};
  for (const id of data.unread ?? []) lines[id] = unread;
  for (const [id, at] of nearest) {
    const today = new Date(at).toDateString() === new Date(now).toDateString();
    lines[id] = new Intl.DateTimeFormat(language, {
      ...(today ? {} : { month: "short", day: "numeric" }),
      hour: "2-digit",
      minute: "2-digit",
    }).format(at);
  }
  return lines;
}

/** The one answer about everybody's timers: read while the cards are looked at, once a minute, and after a change. */
export function useTimers(looking: boolean) {
  const [data, setData] = useState<SchedulesSnapshot>();
  const [changes, setChanges] = useState(0);
  useEffect(() => {
    if (!looking) return;
    return pollVisible(EVERY_MS, async (signal) => {
      // Unread, the cards and rows say nothing rather than something wrong; the member's own list says what failed.
      const next = await getSchedules(undefined, signal).catch(() => undefined);
      if (!signal.aborted) setData(next);
    });
  }, [looking, changes]);
  const reread = useCallback(() => setChanges((n) => n + 1), []);
  return { data: looking ? data : undefined, reread };
}

/** One member's share of the answer; `count` of both kinds, and none when not all of them are known. */
export function timersOf(data: SchedulesSnapshot | undefined, memberId: string) {
  const own = data?.own?.filter((one) => one.agentId === memberId) ?? [];
  const unread = !!data?.unread?.includes(memberId);
  const plans = data?.plans.filter((plan) => plan.agentId === memberId).length ?? 0;
  return { own, unread, count: unread ? 0 : plans + own.length };
}

/** The people of the crew's cards, each with the line of its timers. */
export function useTimerLines<T extends object>(people: Record<string, T>, data: SchedulesSnapshot | undefined) {
  const { unread } = useCopy(COPY);
  const { language } = useLocale();
  if (!data) return people;
  const shown: Record<string, T & { timer?: string }> = { ...people };
  for (const [id, timer] of Object.entries(timerLines(data, language, unread)))
    if (shown[id]) shown[id] = { ...shown[id], timer };
  return shown;
}
