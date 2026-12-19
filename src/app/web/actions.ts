import type { Directory } from "@contract";
import { isConnectedAgent, leaders } from "../../slices/crew/ui/web";
import { resolveRecipient } from "../../slices/inbox/ui/web";
import {
  parseChatAction as parseChat,
  parseMeetingTurnReply as parseTurnReply,
  plain,
  sensitive,
  type ChatPorts,
  type Mode,
} from "../../slices/team-log/ui/web";
import { parseScheduleAction as readScheduleAction, scheduleToolPrompt, type ParsedSchedule } from "../../slices/schedules/ui/web";

export const parseScheduleAction = (raw: string): ParsedSchedule => readScheduleAction(raw, { plain, sensitive });
export { scheduleToolPrompt };

/** The chat rules of team-log, fed with the crew, inbox and schedules facts of this host. */
const ports: ChatPorts = { leaders, isConnectedAgent, resolveRecipient, parseSchedule: parseScheduleAction };

export const parseChatAction = (raw: string, directory: Directory, actorId: string, userInstruction: string, requestId: string) =>
  parseChat(raw, directory, actorId, userInstruction, requestId, ports);
export const parseMeetingTurnReply = (
  raw: string,
  directory: Directory,
  actorId: string,
  participants: readonly { id: string; name: string }[],
  mode: Mode,
) => parseTurnReply(raw, directory, actorId, participants, mode, ports);
