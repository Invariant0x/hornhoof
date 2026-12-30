// F08.2 · the voice reply of the small bridge chat, as the host puts it together. The recorder and the player are
// team-log's own (the chat's composer uses the same), the file goes up through message-media's ports like every other
// file of a direct dialog, and the letter is the ordinary one of the chat, with the file's marker as the whole text. The bridge only places what it is given.
import type { BridgeBody, BridgeVoice, BridgeVoiceSend, Receipt } from "@contract";
import { uploadMedia } from "../../slices/shared/message-media/ui/web";
import { FileBody, VoiceReply, marker, type MediaFile } from "../../slices/shared/team-log/ui/web";
import { directConversation } from "../../slices/shared/inbox/ui/web";
import { memberMedia } from "./delivery";

export const bridgeVoice: BridgeVoice = { Record: VoiceReply };

/** Whoever reads the chat sees its files as in the Communications centre, the captain or not. */
export const bridgeBody: BridgeBody = ({ body, agentId }) => (
  <FileBody body={body} thread={directConversation(agentId)} media={memberMedia} />
);

type Log = Array<{ who: "me" | "mira"; body: string }>;

/** Recordings that went up and whose letter did not: a retry after a refusal sends the same letter body again and
 *  never uploads the file a second time. */
const uploaded = new WeakMap<File, { agentId: string; body: string }>();

export function voiceTo(p: {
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
    const answer = await p.reply(agentId, body, [...history], told);
    uploaded.delete(file);
    return { body, answer };
  };
}
