import { useCallback, useEffect, useRef, useState } from "react";
import { api, cleanText, keepSame, pollVisible } from "#api";

/** READ: the signed-in person's unread lines and the last line an agent said to them; one summary for every screen. */
/** `why`: by agent, why the person's letter still waits; `said`: what the client or the provider said of it. `plan`: the newest plan the officer showed in the person's talk and nobody started yet, as its JSON block. */
/** `reach`: the agents a member may write to; the captain writes to every one and is told none. */
/** `unreadBy`: the unread answers of each agent that has some, and the unread lines of each group, by `group:<id>`. */
export type InboxSummary = { unreadBy?: Readonly<Record<string, number>>; plan?: { id: string; block: string }; why?: Readonly<Record<string, string>>; said?: Readonly<Record<string, string>>; writing?: readonly string[]; reach?: readonly string[]; latest?: { agentId: string; id: string; body: string; unread: boolean } };

export type SummaryPorts = {
  get(signal?: AbortSignal): Promise<InboxSummary>;
  post(conversation: string, through: string): Promise<unknown>;
};

const SUMMARY_PATH = "/api/shared/inbox/summary";
const READ_THROUGH_PATH = "/api/shared/inbox/read-through";

/** How often the one summary is asked again while the page is visible. */
const SUMMARY_MS = 10_000;

const serverPorts: SummaryPorts = {
  get: (signal) => api<InboxSummary>(SUMMARY_PATH, { signal }),
  post: (conversation, through) => api(READ_THROUGH_PATH, { method: "POST", body: JSON.stringify({ conversation, through }) }),
};

/** The newest line id of an open direct dialog, from the one summary: WorkChat loads the dialog once when it lacks it.
 *  The summary names one line, of whoever spoke last: of another agent the number of unread answers tells. */
export function freshFor(summary: InboxSummary | undefined, agentId: string | undefined): string | undefined {
  if (!agentId) return undefined;
  if (summary?.latest?.agentId === agentId) return summary.latest.id;
  const unread = summary?.unreadBy?.[agentId];
  return unread ? `unread:${unread}` : undefined;
}

/** The number a screen shows for the whole of Communications: the marks of the rows it lists (agents, and groups as
 *  `group:<id>`), added up. What has no row to carry its mark is not counted either. */
export const unreadOf = (summary: InboxSummary, listed: readonly string[]) =>
  listed.reduce((sum, key) => sum + (summary.unreadBy?.[key] ?? 0), 0);

/** The conversation key of a direct chat with an agent, from the person's side. */
export const directConversation = (agentId: string) => `direct:${agentId}`;

/**
 * The public text of one chat line: the same cleaning `loadChatOf` gives every line of a loaded chat, so a card
 * and the chat show the same words for an ID, whole: only what a model is given of the talk is cut. An agent's answer
 * is kept as it came; `readLine` (the host's) takes out what was meant for the app.
 */
export function publicLine(text: string, agentId: string, readLine: (agentId: string, text: string) => string): string {
  return readLine(agentId, cleanText(text));
}

function shown(raw: InboxSummary, clean: (agentId: string, body: string) => string): InboxSummary {
  const unreadBy = raw.unreadBy ?? {};
  // Whole: a long line is cut on screen by the card's styles, never here (no broken emoji, no second cut).
  const body = raw.latest ? clean(raw.latest.agentId, raw.latest.body) : "";
  const writing = { ...(raw.writing?.length ? { writing: raw.writing } : {}), ...(raw.plan ? { plan: raw.plan } : {}), ...(raw.why ? { why: raw.why } : {}), ...(raw.said ? { said: raw.said } : {}), ...(raw.reach ? { reach: raw.reach } : {}) };
  return raw.latest && body ? { unreadBy, ...writing, latest: { ...raw.latest, body } } : { unreadBy, ...writing };
}

/**
 * One summary source: one GET per refresh, and only the newest request's answer is shown; marking a conversation
 * read is one POST, then a refresh. Once stopped (another user, lost rights) nothing arrives and nothing is sent.
 */
export function summarySource(ports: SummaryPorts, clean: (agentId: string, body: string) => string, onChange: (summary: InboxSummary) => void) {
  const controller = new AbortController();
  let asked = 0;
  const refresh = async () => {
    if (controller.signal.aborted) return;
    const ask = ++asked;
    try {
      const raw = await ports.get(controller.signal);
      if (!controller.signal.aborted && ask === asked) onChange(shown(raw, clean));
    } catch {
      // the last summary stays on a transient failure
    }
  };
  /** `of`: an agent, for the direct chat with them, or a group's `group:<id>`. False: the mark did not reach the server. */
  const read = async (of: string, through: string) => {
    if (controller.signal.aborted) return true;
    const marked = await ports.post(of.startsWith("group:") ? of : directConversation(of), through).then(() => true, () => false);
    await refresh();
    return marked;
  };
  return { refresh, read, stop: () => controller.abort() };
}

/** The host's one summary for the Bridge, the worldless tabs and the Communications centre, per user; nothing without `enabled`. */
export function useInboxSummary(enabled: boolean, userId: string | undefined, clean: (agentId: string, body: string) => string) {
  const [summary, setSummary] = useState<InboxSummary>();
  const cleanRef = useRef(clean);
  cleanRef.current = clean;
  const source = useRef<ReturnType<typeof summarySource>>(undefined);
  useEffect(() => {
    setSummary(undefined);
    if (!enabled) return;
    const current = summarySource(serverPorts, (agentId, body) => cleanRef.current(agentId, body), (next) => setSummary(keepSame<InboxSummary | undefined>(next)));
    source.current = current;
    const stop = pollVisible(SUMMARY_MS, current.refresh);
    return () => {
      stop();
      current.stop();
      if (source.current === current) source.current = undefined;
    };
  }, [enabled, userId]);
  const refresh = useCallback(() => void source.current?.refresh(), []);
  const read = useCallback(async (of: string, through: string) => (await source.current?.read(of, through)) ?? true, []);
  return { summary, refresh, read };
}
