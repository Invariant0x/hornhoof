import { ApiError } from "#api";
import { fetchCopy, prepareCopy, type CopyReview, type TaskCopy } from "./client";
import type { TaskCopiesWords } from "./copy";
import type { Step } from "./CopyCard";
import { refusalCode, refusalFiles, refusalReason } from "./Refusal";
import { runStep } from "./steps";

/**
 * The task mode: one task's copy, as the host shows it in the task (owner only). Every step is the owner's press;
 * a refusal is said in plain words, the copy is read again and the steps are offered again. `stop()` (the card going
 * away, or another task's key) aborts what is under way and nothing more is told.
 */
export type TaskStep = Step | "prepare";
export type TaskState = Readonly<{
  /** The copies were read once (or given). */
  loaded: boolean;
  /** This task's copy while it lives; none, or a removed one, is no copy (prepare is offered). */
  copy?: TaskCopy;
  review?: CopyReview;
  /** The step under way. */
  busy?: TaskStep;
  /** Why the last step or read did not happen, in plain words. */
  error?: string;
  /** The files the refusal names (copy_has_work), when the answer carried them. */
  files?: readonly string[];
  /** Why integrate wants a review (a code), when the answer carried it. */
  reason?: string;
  /** The code of that refusal, which says whose reason it is (the review's, or the machine's). */
  code?: string;
}>;

/** The words for a refusal: the slice's own for a known code, else the server's text, else a plain "refused". */
export function refusalText(error: unknown, t: TaskCopiesWords): string {
  const code = error instanceof ApiError && "code" in error && typeof error.code === "string" ? error.code : undefined;
  if (code && Object.hasOwn(t.refusals, code)) return t.refusals[code as keyof TaskCopiesWords["refusals"]];
  return error instanceof Error && error.message ? error.message : t.refused;
}

/** What a refused step leaves to say: the words, the files, the reason and the code that says whose reason it is. */
export type StepRefusal = { error: string; files?: readonly string[]; reason?: string; code?: string };

/** A refused or failed step as the card says it (the task card and the list alike). */
export function stepRefusal(error: unknown, t: TaskCopiesWords): StepRefusal {
  return { error: refusalText(error, t), files: refusalFiles(error), reason: refusalReason(error), code: refusalCode(error) };
}

const living = (copy: TaskCopy | undefined) => (copy && !copy.removedAt ? copy : undefined);
const latest = (copies: readonly TaskCopy[], taskId: string) => living(copies.filter((c) => c.taskId === taskId).at(-1));

export function taskCopy(taskId: string, t: TaskCopiesWords, initial?: readonly TaskCopy[]) {
  let state: TaskState = initial ? { loaded: true, copy: latest(initial, taskId) } : { loaded: false };
  let stopped = false;
  const listeners = new Set<() => void>();
  const running = new Set<AbortController>();
  const set = (next: Partial<TaskState>) => {
    if (stopped) return;
    state = { ...state, ...next };
    for (const listener of listeners) listener();
  };
  const fresh = () => {
    const controller = new AbortController();
    running.add(controller);
    return controller;
  };

  async function load() {
    if (stopped) return;
    const controller = fresh();
    try {
      // Only this task's copy (GET /{task}), never the company's list.
      const { copy } = await fetchCopy(taskId, controller.signal);
      if (!controller.signal.aborted) set({ loaded: true, copy: living(copy) });
    } catch (error) {
      if (controller.signal.aborted) return;
      // 404 (no_copy): the task has no copy yet; that is no error.
      if (error instanceof ApiError && error.status === 404) set({ loaded: true, copy: undefined });
      else set({ loaded: true, error: refusalText(error, t) });
    } finally {
      running.delete(controller);
    }
  }

  async function act(step: TaskStep) {
    if (stopped || state.busy) return;
    set({ busy: step, error: undefined, files: undefined, reason: undefined, code: undefined });
    const controller = fresh();
    try {
      if (step === "prepare") await prepareCopy(taskId, controller.signal);
      else {
        const review = await runStep(step, taskId, controller.signal);
        if (review && !controller.signal.aborted) set({ review });
      }
    } catch (error) {
      if (!controller.signal.aborted) set(stepRefusal(error, t));
    } finally {
      running.delete(controller);
    }
    // Refused or done, the copy is read again; then the steps are offered again.
    await load();
    set({ busy: undefined });
  }

  return {
    get: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    load,
    act,
    stop() {
      stopped = true;
      for (const controller of running) controller.abort();
      running.clear();
    },
  };
}

export type TaskCopyCard = ReturnType<typeof taskCopy>;
