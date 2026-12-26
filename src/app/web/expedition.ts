import { readTasks } from "../../slices/shared/assignments/ui/web";
import { loadPurpose, purposeFrom, type Purpose } from "../../slices/shared/goals/ui/web";
import type { Project } from "./project";

/** The current purpose: the server records when there is a project, else what this browser remembers. */
export function currentPurpose(remote: Project | undefined, title: string): Purpose {
  if (!remote) return loadPurpose(title, readTasks);
  return purposeFrom(remote.goal(), remote.work(), title);
}
