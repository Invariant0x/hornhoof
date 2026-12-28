import type { Directory } from "@contract";
import { activeAccount, goneIds, isConnectedAgent, leaders, officerOf } from "../../slices/shared/crew/ui/web";
import { type CrewReads, resolveRecipient } from "../../slices/shared/inbox/ui/web";
import {
  parseChatAction as parseChat,
  parseMeetingTurnReply as parseTurnReply,
  type ChatPorts,
  type ConsentPorts,
  type Mode,
} from "../../slices/shared/team-log/ui/web";

/** Bind the same roster and inbox lookup to chat, meeting replies and consent checks. */
export function createChatActions(dismissed: readonly string[]) {
  const crew: CrewReads = {
    officer: officerOf,
    gone: (directory) => goneIds(directory, dismissed),
    confirmed: (directory, member) => Boolean(activeAccount(directory, member)),
  };
  const ports: ChatPorts & ConsentPorts = {
    leaders, isConnectedAgent, activeAccount,
    resolveRecipient: (directory, sender, intent) => resolveRecipient(directory, sender, intent, crew),
  };

  return {
    consentPorts: ports,
    parseChatAction: (raw: string, directory: Directory, actorId: string, requestId: string) =>
      parseChat(raw, directory, actorId, requestId, ports),
    parseMeetingTurnReply: (
      raw: string,
      directory: Directory,
      actorId: string,
      participants: readonly { id: string; name: string }[],
      mode: Mode,
    ) => parseTurnReply(raw, directory, actorId, participants, mode, ports),
  };
}
