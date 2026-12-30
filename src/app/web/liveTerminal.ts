import { uploadMedia } from "../../slices/shared/message-media/ui/web";
import { marker } from "../../slices/shared/team-log/ui/web";
import { directConversation } from "../../slices/shared/inbox/ui/web";
import { layFile } from "../../slices/shared/terminals/ui/web";

/** A file dropped on a terminal goes up like any other file of the direct dialog, then is laid beside the agent's work. */
export const layOnTerminal = async (agentId: string, file: File) =>
  layFile(agentId, marker(await uploadMedia(directConversation(agentId), file)));
