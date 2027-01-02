import { useCallback, useEffect, useRef, useState } from "react";
import { api, cleanText, keepSame, pollVisible } from "#api";
import type { Marks } from "@contract";
import type { Doing } from "#controls";
import type { Letter } from "./box";

/** READ: what of the chat every screen shows: one summary per signed-in person, which the server holds until it changes. */

/** Why the person's letters to an agent still wait; `said`: what the client or the provider said of it. */
export type Waits = Readonly<{ why: string; said?: string; until?: number }>;

export type InboxSummary = {
  revision?: number | string;
  /** The unread answers of each agent that has some, and the unread lines of each group, by `group:<id>`. */
  unreadBy?: Readonly<Record<string, number>>;
  /** The last line of each group, by `group:<id>`. */
  newest?: Readonly<Record<string, string>>;
  latest?: Letter;
  /** How far the person's own letters are. */
  mine?: Marks;
  /** The agents whose program is in a turn right now. */
  atWork?: readonly string[];
  /** Of those at work the letter the turn is about, where this person may read it. */
  doing?: Readonly<Record<string, Doing>>;
  /** The talks in which an agent is at a letter of this person right now: an agent's id or `group:<id>`. */
  writing?: readonly string[];
  why?: Readonly<Record<string, Waits>>;
  /** For a member, whom they may write to; the captain writes to every one and is told none. */
  reach?: readonly Readonly<{ id: string; name: string }>[];
};

export type SummaryPorts = {
  get(after?: InboxSummary["revision"], signal?: AbortSignal): Promise<InboxSummary>;
  post(of: string, at: number): Promise<unknown>;
};

const SUMMARY_PATH = "/api/shared/inbox/summary";
const READ_PATH = "/api/shared/inbox/read";

/** The summary is asked again at once; news that keeps coming asks no more often than this. */
const FLOOR_MS = 100;
/** How long a held ask that failed waits before the next. */
const FAILED_MS = 1_000;

const serverPorts: SummaryPorts = {
  get: (after, signal) => api<InboxSummary>(after === undefined ? SUMMARY_PATH : `${SUMMARY_PATH}?after=${encodeURIComponent(after)}`, { signal }),
  post: (of, at) => api(READ_PATH, { method: "POST", body: JSON.stringify({ with: of, at }) }),
};

/** The agent who wrote the letter to a person, not into a group. */
const answerOf = (letter: Letter | undefined) =>
  letter && letter.from.kind === "agent" && !letter.to.some((to) => to.startsWith("group:")) ? letter.from.id : undefined;

/** The newest line id of an open dialog, from the one summary: WorkChat reads the dialog once when it lacks it.
 *  Of a group (`group:<id>`) the summary names its last line. Of an agent it names one letter, of whoever wrote last:
 *  of another agent the number of unread answers tells. */
export function freshFor(summary: InboxSummary | undefined, key: string | undefined): string | undefined {
  if (!key) return undefined;
  if (key.startsWith("group:")) return summary?.newest?.[key];
  if (answerOf(summary?.latest) === key) return summary?.latest?.id;
  const unread = summary?.unreadBy?.[key];
  return unread ? `unread:${unread}` : undefined;
}

/** The newest answer as the bridge shows it. */
export function previewOf(summary: InboxSummary) {
  const { latest, unreadBy } = summary;
  const agentId = answerOf(latest);
  return latest && agentId ? { agentId, id: latest.id, body: latest.text, unread: !!unreadBy?.[agentId] } : undefined;
}

/** The number a screen shows for the whole of Communications: the marks of the rows it lists (agents, and groups as
 *  `group:<id>`), added up. What has no row to carry its mark is not counted either. */
export const unreadOf = (summary: InboxSummary, listed: readonly string[]) =>
  listed.reduce((sum, key) => sum + (summary.unreadBy?.[key] ?? 0), 0);

/** The conversation key of a direct chat with an agent, from the person's side: where its files lie. */
export const directConversation = (agentId: string) => `direct:${agentId}`;

function shown({ unreadBy = {}, latest, ...rest }: InboxSummary): InboxSummary {
  // The revision is for the next ask only.
  delete rest.revision;
  // Whole: a long line is cut on screen by the card's styles, never here (no broken emoji, no second cut).
  const text = latest ? cleanText(latest.text) : "";
  return { unreadBy, ...rest, ...(latest && text ? { latest: { ...latest, text } } : {}) };
}

/**
 * One summary source: only the newest request's answer is shown; marking a talk read is one POST, then a refresh.
 * Once stopped (another user, lost rights) nothing arrives and nothing is sent.
 */
export function summarySource(ports: SummaryPorts, onChange: (summary: InboxSummary) => void) {
  const controller = new AbortController();
  let asked = 0;
  let revision: InboxSummary["revision"];
  /** `held`: the server answers when something has changed since the last answer. */
  const refresh = async (held?: boolean) => {
    if (controller.signal.aborted) return;
    const ask = ++asked;
    try {
      const raw = await ports.get(held ? revision : undefined, controller.signal);
      if (controller.signal.aborted || ask !== asked) return;
      revision = raw.revision;
      onChange(shown(raw));
    } catch {
      // the last summary stays on a transient failure
      if (held) await new Promise((done) => setTimeout(done, FAILED_MS));
    }
  };
  /** `of`: an agent, or a group's `group:<id>`; seen up to the letter of `at`. False: the mark did not reach the server. */
  const read = async (of: string, at: number) => {
    if (controller.signal.aborted) return true;
    const marked = await ports.post(of, at).then(() => true, () => false);
    await refresh();
    return marked;
  };
  return { refresh, read, stop: () => controller.abort() };
}

/** The summary held at the server, one ask after another while the page is seen. Returns the way to stop. */
export const follow = (source: Pick<ReturnType<typeof summarySource>, "refresh">) => pollVisible(FLOOR_MS, () => source.refresh(true));

/** The host's one summary for the Bridge, the worldless tabs and the Communications centre, per user; nothing without `enabled`. */
export function useInboxSummary(enabled: boolean, userId: string | undefined) {
  const [summary, setSummary] = useState<InboxSummary>();
  const source = useRef<ReturnType<typeof summarySource>>(undefined);
  useEffect(() => {
    setSummary(undefined);
    if (!enabled) return;
    const current = summarySource(serverPorts, (next) => setSummary(keepSame<InboxSummary | undefined>(next)));
    source.current = current;
    const stop = follow(current);
    return () => {
      stop();
      current.stop();
      if (source.current === current) source.current = undefined;
    };
  }, [enabled, userId]);
  const refresh = useCallback(() => void source.current?.refresh(), []);
  const read = useCallback(async (of: string, at: number) => (await source.current?.read(of, at)) ?? true, []);
  return { summary, refresh, read };
}
