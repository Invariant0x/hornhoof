import { Button } from "#controls";
import type { CopyReview, TaskCopy } from "./client";
import type { TaskCopiesWords } from "./copy";
import { machinePhrase } from "./Refusal";
import s from "./task-copies.module.css";

/** The owner's steps on a copy, each an explicit button. */
export type Step = "review" | "check" | "integrate" | "deliver" | "send" | "remove";

export function copyState(c: TaskCopy, t: TaskCopiesWords): string {
  if (c.removedAt) return c.removedWhy === "space" ? t.removedForSpace : t.removed;
  if (c.sent) return `${t.sent} · ${c.sent.commit.slice(0, 8)}`;
  if (c.integrated) return `${t.integrated} · ${c.integrated.commit.slice(0, 8)}`;
  if (!c.check) return t.notChecked;
  return c.check.passed ? t.passed : t.failed;
}

const WAITS_MACHINE = "waits_machine";

/** Whether the checks wait for the machine of the agents (`waits_machine`, with or without a reason). */
export function waitsForMachine(state: string | undefined): boolean {
  return state === WAITS_MACHINE || (state?.startsWith(WAITS_MACHINE + ":") ?? false);
}

/** The reason that state names, if any (`waits_machine:foreign` is `foreign`). */
function machineReason(state: string | undefined): string | undefined {
  return state?.startsWith(WAITS_MACHINE + ":") ? state.slice(WAITS_MACHINE.length + 1) : undefined;
}

/** The state of the project's checks in the owner's words: none for a state the server did not say (or a new one). */
export function checkRunState(state: string | undefined, t: TaskCopiesWords): string | undefined {
  if (waitsForMachine(state)) return t.checkRunWaitsMachine;
  switch (state) {
    case "none":
      return t.checkRunNone;
    case "running":
      return t.checkRunRunning;
    case "expired":
      return t.checkRunExpired;
    case "waits":
      return t.checkRunWaits;
    case "delivered:passed":
      return t.checkRunPassed;
    case "delivered:failed":
      return t.checkRunFailed;
    case "delivered:timeout":
      return t.checkRunTimeout;
    case "delivered:error":
      return t.checkRunError;
    case "refused:receipt_stale":
      return t.checkRunStale;
    default:
      return undefined;
  }
}

type Props = {
  copy: TaskCopy;
  review?: CopyReview;
  t: TaskCopiesWords;
  /** Every step is off (a step under way, or the host locked the controls). */
  disabled: boolean;
  /** The id of the note that says why the steps are off, when the host locked them. */
  describedBy?: string;
  onStep: (step: Step) => void;
};

/** One task copy: its branch, base, state, the failed check items, the review, and the steps while it lives. */
export function CopyCard({ copy: c, review, t, disabled, describedBy, onStep }: Props) {
  const step = (name: Step, label: string, off = false) => (
    <Button type="button" disabled={disabled || off} aria-describedby={describedBy} onClick={() => onStep(name)}>
      {label}
    </Button>
  );
  return (
    <article className={s.card}>
      <div className={s.row}>
        <strong>{c.taskId}</strong>
        <code>{c.branch}</code>
        <span className={s.sub}>
          {t.base}: <code>{c.base}</code> · <code>{c.url}</code>
        </span>
        <span className={s.badge}>{copyState(c, t)}</span>
      </div>
      {c.check && !c.check.passed && (
        <ul className={s.items}>
          {c.check.items
            .filter((i) => !i.ok)
            .map((i) => (
              <li key={i.name}>
                {i.name}: {i.detail}
              </li>
            ))}
        </ul>
      )}
      {review && (
        <div className={s.items}>
          <strong>{t.commits}</strong>
          <pre>{review.commits.join("\n")}</pre>
          <strong>{t.files}</strong>
          <pre>{review.files.join("\n")}</pre>
        </div>
      )}
      {!c.removedAt && c.integrated && !c.sent && c.checkRun !== undefined && (
        <div className={s.items}>
          <span>{checkRunState(c.checkRun, t)}</span>
          {waitsForMachine(c.checkRun) && <p className={s.sub}>{machinePhrase(machineReason(c.checkRun), t)}</p>}
          {c.checkRun !== "delivered:passed" && <p className={s.sub}>{t.sendClosed}</p>}
        </div>
      )}
      {!c.removedAt && (
        <div className={s.row}>
          {step("review", t.review)}
          {step("check", t.check)}
          {step("integrate", t.integrate, !c.check?.passed)}
          {c.checkRun === "waits" && !c.sent && step("deliver", t.deliver)}
          {!waitsForMachine(c.checkRun) && step("send", t.send, !c.integrated)}
          {step("remove", t.remove)}
        </div>
      )}
    </article>
  );
}
