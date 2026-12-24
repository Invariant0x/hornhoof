import type { Brief, Directory } from "@contract";
import { firstTask } from "../ui/web/plan";

/** The launch an approval would hand over, or undefined when the first task is held back. */
export function launchOf(plan: Brief, team: Directory) {
  const first = firstTask(plan, team);
  return first && "launch" in first ? first : undefined;
}
