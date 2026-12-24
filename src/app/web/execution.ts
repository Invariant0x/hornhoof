import { useCopy } from "#locale";
import { activeAccount, agentContext, officerOf } from "../../slices/shared/crew/ui/web";
import { useTaskExecution } from "../../slices/shared/assignments/ui/web";
import { runTask } from "../../slices/shared/task-turns/ui/web";
import { chatTurnAt } from "../../slices/shared/providers/ui/web";
import { backend } from "./route";
import { fetchAgentSkillInstructions } from "../../slices/shared/skills/ui/web";
import type { Purpose } from "../../slices/shared/goals/ui/web";
import type { Project } from "./project";
import { words } from "./words";
import type { Directory } from "@contract";

type Context = {
  server?: Project;
  directory: Directory;
  purpose: Purpose;
  confirmed?: boolean;
  paused: boolean;
  skillLibrary?: () => readonly { label: string }[];
};

/** Running a task, fed with the provider client, the crew and skills rules and the wording of this host. */
export function useExecution(context: Context) {
  const t = useCopy(words);
  const execution = useTaskExecution(context, {
    backend,
    chatAt: chatTurnAt,
    activeAccount,
    agentContext,
    officer: officerOf,
    skillInstructions: fetchAgentSkillInstructions,
    skillLibrary: context.skillLibrary,
    messages: { paused: t.paused, cancelled: t.cancelled, failed: t.failed, unavailable: t.unavailable },
  });
  return { ...execution, run: runTask };
}
