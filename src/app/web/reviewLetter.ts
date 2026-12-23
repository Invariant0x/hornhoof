import { useMemo } from "react";
import { reviewRefusalPhrase } from "../../slices/shared/providers/ui/web";
import { teamReviews } from "../../slices/shared/assignments/ui/web";
import type { useExecution } from "./execution";

type Task = Parameters<typeof teamReviews>[0][number];

/**
 * F91 in the host: the reviews of the tasks it holds (for the Bridge's map) and the execution's props of Assignments:
 * the run and the task's meeting, the last two only with a link.
 */
export function useReviewHost(deps: {
  items: readonly Task[];
  execution: Pick<ReturnType<typeof useExecution>, "run">;
  canLink: boolean;
  meet: (ids: readonly string[] | undefined, options: { task: Task }) => void;
}) {
  const { items, execution, canLink, meet } = deps;
  const reviews = useMemo(() => teamReviews(items), [items]);
  const assignments = {
    reviewRefusalPhrase,
    onRun: canLink ? execution.run : undefined,
    onReturn: canLink ? execution.run : undefined,
    onMeeting: canLink ? (task: Task) => meet(task.ownerIds, { task }) : undefined,
  };
  return { reviews, assignments };
}
