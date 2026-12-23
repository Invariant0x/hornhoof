import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import { fetchCopies, prepareCopy, type CopyReview, type TaskCopy } from "./client";
import { copy } from "./copy";
import { CopyCard } from "./CopyCard";
import { runStep } from "./steps";
import { stepRefusal } from "./oneTask";
import { Refusal } from "./Refusal";
import { TaskCopyCard } from "./TaskCopy";
import s from "./task-copies.module.css";

export type TaskCopiesProps = Partial<Feature> & {
  /** The panel (no taskId) takes the owner by default; the task mode only an explicit `owner === true`. */
  owner?: boolean;
  /** Copies already known to the host (tests and static renders); otherwise they are loaded. */
  initial?: TaskCopy[];
  /** The task mode: only this task's copy and its steps, no id to type. */
  taskId?: string;
  /** Every step off with the reason said; the state is still read. */
  locked?: boolean;
};

/**
 * With a taskId: the task mode, only for an explicit owner (the panel's owner-by-default does not apply), nothing
 * otherwise. Without: the owner's panel as it was.
 */
export default function TaskCopiesView(props: TaskCopiesProps) {
  if (props.taskId === undefined) return <Panel {...props} />;
  if (props.owner !== true || !props.taskId) return null;
  return <TaskCopyCard taskId={props.taskId} locked={props.locked} initial={props.initial} />;
}

/** Owner's panel: one row per task copy, every step an explicit button. */
function Panel({ owner = true, initial }: TaskCopiesProps) {
  const t = useCopy(copy);
  const [copies, setCopies] = useState<TaskCopy[]>(initial ?? []);
  const [task, setTask] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [files, setFiles] = useState<readonly string[]>();
  const [reason, setReason] = useState<string>();
  const [code, setCode] = useState<string>();
  const [reviews, setReviews] = useState<Record<string, CopyReview>>({});
  const mounted = useRef(true);
  const ctrl = useRef<AbortController | null>(null);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const res = await fetchCopies(signal);
        if (mounted.current && !signal?.aborted) setCopies(res.copies);
      } catch (err) {
        if (mounted.current && !signal?.aborted) setError(err instanceof Error ? err.message : t.loadFailed);
      }
    },
    [t.loadFailed],
  );

  useEffect(() => {
    mounted.current = true;
    if (!owner || initial) return () => { mounted.current = false; };
    const c = new AbortController();
    void load(c.signal);
    return () => {
      mounted.current = false;
      c.abort();
      ctrl.current?.abort();
    };
  }, [load, owner, initial]);

  const run = useCallback(
    async (fn: (signal: AbortSignal) => Promise<unknown>) => {
      ctrl.current?.abort();
      const c = new AbortController();
      ctrl.current = c;
      setBusy(true);
      setError("");
      setFiles(undefined);
      setReason(undefined);
      setCode(undefined);
      try {
        await fn(c.signal);
        await load(c.signal);
      } catch (err) {
        if (mounted.current && !c.signal.aborted) {
          const said = stepRefusal(err, t);
          setError(said.error);
          setFiles(said.files);
          setReason(said.reason);
          setCode(said.code);
        }
      } finally {
        if (mounted.current) setBusy(false);
      }
    },
    [load, t],
  );

  if (!owner) {
    return (
      <section className={s.root}>
        <h3>{t.title}</h3>
        <p className={s.sub}>{t.ownerOnly}</p>
      </section>
    );
  }

  return (
    <section className={s.root}>
      <h3>{t.title}</h3>
      <p className={s.sub}>{t.subtitle}</p>
      {files?.length || reason ? <Refusal text={error} files={files} reason={reason} code={code} t={t} /> : <Notice error>{error}</Notice>}
      <form
        className={s.row}
        onSubmit={(e) => {
          e.preventDefault();
          const id = task.trim();
          if (id) void run((signal) => prepareCopy(id, signal)).then(() => setTask(""));
        }}
      >
        <input aria-label={t.taskId} placeholder={t.taskId} value={task} disabled={busy} onChange={(e) => setTask(e.target.value)} />
        <Button type="submit" disabled={busy || !task.trim()}>
          {t.prepare}
        </Button>
      </form>
      {copies.length === 0 && <p className={s.sub}>{t.empty}</p>}
      {copies.map((c) => (
        <CopyCard
          key={c.taskId}
          copy={c}
          review={reviews[c.taskId]}
          t={t}
          disabled={busy}
          onStep={(step) =>
            void run(async (signal) => {
              const review = await runStep(step, c.taskId, signal);
              if (review) setReviews((prev) => ({ ...prev, [c.taskId]: review }));
            })
          }
        />
      ))}
    </section>
  );
}
