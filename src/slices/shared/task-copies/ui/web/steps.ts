import { checkCopy, deliverCopy, integrateCopy, removeCopy, reviewCopy, sendCopy, type CopyReview } from "./client";
import type { Step } from "./CopyCard";

/** One step of the owner on a task's copy; a review answers with what the copy adds to its base. */
export async function runStep(step: Step, task: string, signal: AbortSignal): Promise<CopyReview | undefined> {
  switch (step) {
    case "review":
      return (await reviewCopy(task, signal)).review;
    case "check":
      await checkCopy(task, signal);
      return undefined;
    case "integrate":
      await integrateCopy(task, signal);
      return undefined;
    case "deliver":
      await deliverCopy(task, signal);
      return undefined;
    case "send":
      await sendCopy(task, signal);
      return undefined;
    case "remove":
      await removeCopy(task, signal);
      return undefined;
  }
}
