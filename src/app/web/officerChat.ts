import type { Directory } from "@contract";
import { chatLines, talk, type ChatLine } from "../../slices/shared/inbox/ui/web";

export type { ChatLine };

/** A crew member's saved direct chat, for both Bridge and Communications centre (also while the agent is offline). */
export async function loadChatOf(id: string, directory: Directory, signedIn: boolean): Promise<ChatLine[]> {
  if (!signedIn || !directory.members.some((m) => m.id === id && m.kind === "agent" && !m.excluded)) return [];
  return chatLines((await talk(id)).letters, id);
}
