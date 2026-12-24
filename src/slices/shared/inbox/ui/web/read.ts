import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "#api";
import { sanitizePublicHistory } from "./hostInbox";

/** READ: the signed-in person's unread lines and the last line an agent said to them; one summary for every screen. */
/** `plan`: the newest plan the officer showed in the person's talk, as its JSON block; `go` names the answer that took the person's yes to it. */
export type InboxSummary = { unread: number; plan?: { id: string; block: string; go?: string }; writing?: readonly string[]; latest?: { agentId: string; id: string; body: string; unread: boolean } };

export type SummaryPorts = {
  get(signal?: AbortSignal): Promise<InboxSummary>;
  post(conversation: string, through: string): Promise<unknown>;
};

const SUMMARY_PATH = "/api/shared/inbox/summary";
const READ_THROUGH_PATH = "/api/shared/inbox/read-through";
const PLAN_CLOSED_PATH = "/api/shared/inbox/plan-closed";

/** "Cancel" on the officer's plan: the server keeps it closed, over reloads and on every device. */
export const closePlan = (agentId: string, through: string) =>
  api(PLAN_CLOSED_PATH, { method: "POST", body: JSON.stringify({ conversation: directConversation(agentId), through }) });
/** How often the one summary is asked again while the page is visible. */
const SUMMARY_MS = 10_000;

const serverPorts: SummaryPorts = {
  get: (signal) => api<InboxSummary>(SUMMARY_PATH, { signal }),
  post: (conversation, through) => api(READ_THROUGH_PATH, { method: "POST", body: JSON.stringify({ conversation, through }) }),
};

/** The newest line id of an open direct dialog, from the one summary: WorkChat loads the dialog once when it lacks it. */
export function freshFor(summary: InboxSummary | undefined, agentId: string | undefined): string | undefined {
  return agentId && summary?.latest?.agentId === agentId ? summary.latest.id : undefined;
}

/** The conversation key of a direct chat with an agent, from the person's side. */
export const directConversation = (agentId: string) => `direct:${agentId}`;

/**
 * The public text of one chat line: the same cleaning `loadChatOf` gives every line of a loaded chat, so a card
 * and the chat show the same words for an ID. The officer's replies also lose the project tool blocks.
 */
export function publicLine(text: string, officer: boolean, sanitizeProjectToolReply: (text: string) => string): string {
  const clean = sanitizePublicHistory([{ role: "assistant", text }])[0]?.text ?? "";
  return officer ? sanitizeProjectToolReply(clean) : clean;
}

function shown(raw: InboxSummary, clean: (agentId: string, body: string) => string): InboxSummary {
  const unread = Number.isFinite(raw.unread) && raw.unread > 0 ? Math.floor(raw.unread) : 0;
  // Whole: a long line is cut on screen by the card's styles, never here (no broken emoji, no second cut).
  const body = raw.latest ? clean(raw.latest.agentId, raw.latest.body) : "";
  const writing = { ...(raw.writing?.length ? { writing: raw.writing } : {}), ...(raw.plan ? { plan: raw.plan } : {}) };
  return raw.latest && body ? { unread, ...writing, latest: { ...raw.latest, body } } : { unread, ...writing };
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
  const read = async (agentId: string, through: string) => {
    if (controller.signal.aborted) return;
    try {
      await ports.post(directConversation(agentId), through);
    } catch {
      // the server keeps its cursor; the next summary tells the truth
    }
    await refresh();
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
    const current = summarySource(serverPorts, (agentId, body) => cleanRef.current(agentId, body), setSummary);
    source.current = current;
    void current.refresh();
    const timer = window.setInterval(() => {
      if (!document.hidden) void current.refresh();
    }, SUMMARY_MS);
    return () => {
      current.stop();
      clearInterval(timer);
      if (source.current === current) source.current = undefined;
    };
  }, [enabled, userId]);
  const refresh = useCallback(() => void source.current?.refresh(), []);
  const read = useCallback((agentId: string, through: string) => void source.current?.read(agentId, through), []);
  return { summary, refresh, read };
}
