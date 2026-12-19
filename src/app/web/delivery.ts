import type { Directory } from "@contract";
import { useCopy } from "#locale";
import { activeAccount, agentContext } from "../../slices/crew/ui/web";
import { sanitizePublicHistory, useInboxDelivery, type HistoryEntry } from "../../slices/inbox/ui/web";
import { fetchAgentSkillInstructions } from "../../slices/skills/ui/web";
import { meetingToolPrompt } from "../../slices/team-log/ui/web";
import { parseMeetingTurnReply } from "./actions";
import { words } from "./words";

export { sanitizePublicHistory, type HistoryEntry };

type Params = Omit<Parameters<typeof useInboxDelivery>[0], "ports">;

/** The inbox delivery of inbox, fed with the crew, skills and meeting rules and the wording of this host. */
export function useHostInbox(params: Params & { directory: Directory }) {
  const t = useCopy(words);
  const messages = { paused: t.paused, cancelled: t.cancelled, failed: t.failed, unavailable: t.unavailable, noAccess: t.noAccess };
  return useInboxDelivery({
    ...params,
    ports: {
      activeAccount,
      agentContext,
      skillInstructions: fetchAgentSkillInstructions,
      meetingToolPrompt,
      parseMeetingTurnReply,
      messages,
    },
  });
}
