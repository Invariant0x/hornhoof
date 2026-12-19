import { useCopy } from "#locale";
import { activeAccount, agentContext } from "../../slices/crew/ui/web";
import { useTaskExecution } from "../../slices/assignments/ui/web";
import { chatAt } from "../../slices/providers/ui/web";
import { backend } from "./route";
import { fetchAgentSkillInstructions } from "../../slices/skills/ui/web";
import type { Purpose } from "../../slices/goals/ui/web";
import type { Project } from "./project";
import { words } from "./words";
import type { Directory } from "@contract";

type Context = {
  server?: Project;
  directory: Directory;
  purpose: Purpose;
  confirmed?: boolean;
  paused: boolean;
  update: (next: Purpose) => void;
};

/** Running a task, fed with the provider client, the crew and skills rules and the wording of this host. */
export function useExecution(context: Context) {
  const t = useCopy(words);
  return useTaskExecution(context, {
    backend,
    chatAt,
    activeAccount,
    agentContext,
    skillInstructions: fetchAgentSkillInstructions,
    messages: { paused: t.paused, cancelled: t.cancelled, failed: t.failed, unavailable: t.unavailable },
  });
}
