import { ArrowUpRight, ChevronRight, Pencil, Plus, Target } from "lucide-react";
import type { AssignmentsProps, Subgoal, WorkItem } from "@contract";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { pastOf, progressOf, type Row } from "./model";
import { DifficultyBadge, State, Who } from "./TaskParts";
import { copy } from "./copy";
import s from "./goals.module.css";

type Props = Pick<AssignmentsProps, "goal" | "onGoal" | "paused" | "past"> & {
  subgoals: readonly Subgoal[];
  rows: Row[];
  open: (item: WorkItem) => void;
  add?: (id?: string) => void;
};

function Progress({ rows, past }: { rows: Row[]; past?: number }) {
  const t = useCopy(copy);
  const { done, total } = progressOf(rows.map((r) => r.item), past);
  if (!total) return null;
  return (
    <span className={s.progress} data-finished={done === total}>
      <progress value={done} max={total} aria-label={t.complete} />
      <span>
        {done} / {total}
      </span>
    </span>
  );
}

function GoalTaskTitle({ item }: { item: WorkItem }) {
  return (
    <strong>
      {item.title}
      {item.difficulty !== undefined && (
        <>
          {" "}
          <DifficultyBadge difficulty={item.difficulty} />
        </>
      )}
    </strong>
  );
}

export default function Goals({ goal, subgoals, rows, past = {}, onGoal, open, add, paused }: Props) {
  const t = useCopy(copy);
  const branches = new Map(subgoals.map((g) => [g.id, [] as Row[]]));
  const common: Row[] = [];
  for (const row of rows) (branches.get(row.item.goalId ?? "") ?? common).push(row);

  function branch(tasks: Row[], node?: Subgoal) {
    const label = node?.title ?? t.general;
    return (
      <li key={node?.id ?? ""} className={s.branch}>
        <div className={s.head}>
          <h3>{label}</h3>
          {node && onGoal && (
            <button
              type="button"
              className={s.icon}
              aria-label={t.editGoal + " · " + label}
              title={t.editGoal}
              disabled={paused}
              onClick={() => onGoal(node)}
            >
              <Pencil />
            </button>
          )}
          <Progress rows={tasks} past={past[node?.id ?? ""]} />
          {add && (
            <button
              type="button"
              className={s.add}
              aria-label={t.newTask + " · " + label}
              title={t.newTask}
              disabled={paused}
              onClick={() => add(node?.id)}
            >
              <Plus />
              <span>{t.newTask}</span>
            </button>
          )}
        </div>
        {node && (
          <p className={s.why}>
            <span>{t.why}</span>
            {node.reason}
          </p>
        )}
        {tasks.length ? (
          <ul className={s.tasks}>
            {tasks.map((row) => (
              <li key={row.item.id}>
                <button className={s.task} type="button" onClick={() => open(row.item)}>
                  <GoalTaskTitle item={row.item} />
                  <Who row={row} />
                  <State status={row.item.status} />
                  <ChevronRight className={s.arrow} />
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className={s.empty}>{t.noTasks}</p>
        )}
      </li>
    );
  }
  return (
    <section className={s.tree} aria-label={t.goals}>
      <header className={s.root}>
        <Target aria-hidden />
        <div>
          {goal && <small>{t.mainGoal}</small>}
          <h2>{goal || t.noGoal}</h2>
        </div>
        <Progress rows={rows} past={pastOf(past)} />
        {onGoal && (
          <Button variant="primary" disabled={paused} onClick={() => onGoal()}>
            {t.addGoal}
            <ArrowUpRight aria-hidden />
          </Button>
        )}
      </header>
      {(rows.length > 0 || subgoals.length > 0) && (
        <ul className={s.branches}>
          {subgoals.map((g) => branch(branches.get(g.id)!, g))}
          {(common.length > 0 || !!add) && branch(common)}
        </ul>
      )}
    </section>
  );
}
