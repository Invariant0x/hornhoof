// F08.2 · the voice reply of the small bridge chat, as the host puts it together. The recorder and the player are
// team-log's own (the chat's composer uses the same), the file goes up through message-media's ports like every other
// file of a direct dialog, and the letter is the ordinary reply of the chat: the officer's through his turn, anyone
// else's through the chat's reply, with the file's marker as the whole text. The bridge only places what it is given.
import type { BridgeBody, BridgeVoice, BridgeVoiceSend, Receipt } from "@contract";
import { uploadMedia } from "../../slices/shared/message-media/ui/web";
import { FileBody, VoiceReply, marker, type MediaFile } from "../../slices/shared/team-log/ui/web";
import { directConversation, wasSavedError } from "../../slices/shared/inbox/ui/web";
import { memberMedia } from "./delivery";

export const bridgeVoice: BridgeVoice = { Record: VoiceReply };

/** Whoever reads the chat sees its files as in the Communications centre, the captain or not. */
export const bridgeBody: BridgeBody = ({ body, agentId }) => (
  <FileBody body={body} thread={directConversation(agentId)} media={memberMedia} />
);

type Log = Array<{ who: "me" | "mira"; body: string }>;

/** Recordings that went up and whose reply has not come yet: a retry after a refusal sends the same letter body again
 *  and never uploads the file a second time. A recording is dropped from here once its reply worked or was saved. */
const uploaded = new WeakMap<File, { agentId: string; body: string }>();

export function voiceTo(p: {
  officerId?: string;
  officerReply?: (text: string, told?: (receipt: Receipt) => void) => Promise<string>;
  reply: (id: string, text: string, log: Log, told?: (receipt: Receipt) => void) => Promise<string>;
  upload?: (thread: string, file: File) => Promise<MediaFile>;
}): BridgeVoiceSend {
  const upload = p.upload ?? uploadMedia;
  return async (agentId, file, history, told) => {
    const kept = uploaded.get(file);
    let body = kept?.agentId === agentId ? kept.body : undefined;
    if (body === undefined) {
      body = marker(await upload(directConversation(agentId), file));
      uploaded.set(file, { agentId, body });
    }
    try {
      const answer = await (agentId === p.officerId && p.officerReply
        ? p.officerReply(body, told)
        : p.reply(agentId, body, [...history], told));
      uploaded.delete(file);
      return { body, answer };
    } catch (error) {
      if (wasSavedError(error)) {
        uploaded.delete(file);
        throw Object.assign(error instanceof Error ? error : new Error(""), { saved: true as const, body });
      }
      throw error;
    }
  };
}
