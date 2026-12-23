import { useEffect, useId, useMemo, useSyncExternalStore, type ComponentProps } from "react";
import { GitBranch } from "lucide-react";
import { Button, Loading } from "#controls";
import { useCopy } from "#locale";
import type { TaskCopy as Copy } from "./client";
import { copy, type TaskCopiesWords } from "./copy";
import { CopyCard } from "./CopyCard";
import { taskCopy, type TaskState, type TaskStep } from "./oneTask";
import { Refusal } from "./Refusal";
import s from "./task-copies.module.css";

type ViewProps = {
  state: TaskState;
  t: TaskCopiesWords;
  /** The host locked the controls: every step is off and the card says why; the state is still read. */
  locked: boolean;
  onStep: (step: TaskStep) => void;
};

/** One task's copy and its steps; no id to type, the host names the task. */
export function TaskCopyView({ state, t, locked, onStep }: ViewProps) {
  const note = useId();
  const off = locked || !!state.busy;
  const describedBy = locked ? note : undefined;
  const live = state.copy && !state.copy.removedAt ? state.copy : undefined;
  return (
    <section className={s.root} aria-label={t.workingCopy} aria-busy={state.busy ? true : undefined}>
      {locked && (
        <p id={note} className={s.sub}>
          {t.locked}
        </p>
      )}
      <Refusal text={state.error ?? ""} files={state.files} reason={state.reason} code={state.code} t={t} />
      {!state.loaded && <Loading text={t.loading} />}
      {state.copy && <CopyCard copy={state.copy} review={state.review} t={t} disabled={off} describedBy={describedBy} onStep={onStep} />}
      {state.loaded && !live && (
        <div className={s.row}>
          <span className={s.sub}>{t.noCopy}</span>
          <Button type="button" disabled={off} aria-describedby={describedBy} onClick={() => onStep("prepare")}>
            {t.prepare}
          </Button>
        </div>
      )}
    </section>
  );
}

/** The task mode the host shows in a task: read when shown, stopped when it goes away or the task changes. */
export function TaskCopyCard({ taskId, locked = false, initial }: { taskId: string; locked?: boolean; initial?: readonly Copy[] }) {
  const t = useCopy(copy);
  const card = useMemo(() => taskCopy(taskId, t, initial), [taskId, t, initial]);
  const state = useSyncExternalStore(card.subscribe, card.get, card.get);
  useEffect(() => {
    if (!initial) void card.load();
    return () => card.stop();
  }, [card, initial]);
  return <TaskCopyView state={state} t={t} locked={locked} onStep={(step) => void (locked ? undefined : card.act(step))} />;
}

/** The short button the host shows in a task's view to open its working copy. */
export function WorkingCopyButton(props: Omit<ComponentProps<typeof Button>, "children">) {
  const t = useCopy(copy);
  return (
    <Button variant="ghost" {...props}>
      <GitBranch size={15} aria-hidden="true" />
      {t.workingCopy}
    </Button>
  );
}
