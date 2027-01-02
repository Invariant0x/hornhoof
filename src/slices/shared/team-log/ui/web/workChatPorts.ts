import type { MediaPorts } from "./attachments";
import type { GroupMessages, Sent } from "@contract";
import type { ChatPorts, Line, Messages, ThreadKey } from "./workChatState";

type Host = {
  paused: boolean;
  groupPaused: boolean;
  loadConversation: (id: string) => Promise<Messages>;
  onSend: (id: string, text: string, history: Messages) => Promise<Sent>;
  loadGroup: (id: string) => Promise<GroupMessages>;
  onSendGroup: (id: string, text: string, history: GroupMessages, clientId: string) => Promise<Sent>;
  media?: MediaPorts;
  filesIn?: (key: ThreadKey) => boolean;
};

/** "direct:mira" → { kind: "direct", id: "mira" }; an id may itself contain ":". */
export function parseKey(key: string): ThreadKey {
  const at = key.indexOf(":");
  return { kind: key.slice(0, at) === "group" ? "group" : "direct", id: key.slice(at + 1) };
}

/** The store's ports over the host's callbacks: a direct thread uses the first delivery's API, a group the second. */
export function hostPorts(host: () => Host): ChatPorts {
  return {
    paused: (key) => {
      const h = host();
      return parseKey(key).kind === "group" ? h.groupPaused : h.paused;
    },
    media: (key) => {
      const h = host();
      return h.media && (h.filesIn?.(parseKey(key)) ?? true) ? h.media : undefined;
    },
    load: async (key): Promise<Line[]> => {
      const { kind, id } = parseKey(key);
      return kind === "direct" ? host().loadConversation(id) : host().loadGroup(id);
    },
    send: async (key, text, history, clientId) => {
      const { kind, id } = parseKey(key);
      const h = host();
      return kind === "direct" ? h.onSend(id, text, history as Messages) : h.onSendGroup(id, text, history as GroupMessages, clientId);
    },
  };
}
