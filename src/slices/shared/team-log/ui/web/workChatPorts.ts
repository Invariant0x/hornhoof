import type { MediaPorts } from "./attachments";
import type { GroupMessages, Receipt } from "@contract";
import type { ChatPorts, Line, Messages, ThreadKey } from "./workChatState";

type Host = {
  paused: boolean;
  groupPaused?: boolean;
  loadConversation: (id: string) => Promise<Messages>;
  onSend: (id: string, text: string, history: Messages, told?: (r: Receipt) => void) => Promise<string>;
  loadGroup?: (id: string, after?: string) => Promise<GroupMessages>;
  onSendGroup?: (id: string, text: string, history: GroupMessages, clientId: string) => Promise<GroupMessages>;
  media?: MediaPorts;
  filesIn?: (key: ThreadKey) => boolean;
};

/** "direct:mira" → { kind: "direct", id: "mira" }; an id may itself contain ":". */
export function parseKey(key: string): ThreadKey {
  const at = key.indexOf(":");
  return { kind: key.slice(0, at) === "group" ? "group" : "direct", id: key.slice(at + 1) };
}

const noGroups = () => Promise.reject(new Error("groups are not connected"));

/** The store's ports over the host's callbacks: a direct thread uses the first delivery's API, a group the second. */
export function hostPorts(host: () => Host): ChatPorts {
  return {
    paused: (key) => {
      const h = host();
      return parseKey(key).kind === "group" ? (h.groupPaused ?? h.paused) : h.paused;
    },
    media: (key) => {
      const h = host();
      return h.media && (h.filesIn?.(parseKey(key)) ?? true) ? h.media : undefined;
    },
    load: async (key, after): Promise<Line[]> => {
      const { kind, id } = parseKey(key);
      if (kind === "direct") return host().loadConversation(id);
      return (host().loadGroup ?? noGroups)(id, after);
    },
    send: async (key, text, history, clientId, told): Promise<Line[]> => {
      const { kind, id } = parseKey(key);
      const h = host();
      if (kind === "direct") {
        const reply = await h.onSend(id, text, history as Messages, told);
        return reply ? [{ who: "mira", body: reply, at: Date.now() }] : [];
      }
      if (!h.onSendGroup) return noGroups();
      return h.onSendGroup(id, text, history as GroupMessages, clientId);
    },
  };
}
