import { Select, Checkbox } from "#controls";
import type { WorkItem } from "@contract";
import { MAX_DIFFICULTY, MIN_DIFFICULTY, validDifficulty } from "./difficulty";
import { mission } from "./missionCopy";
import s from "./review.module.css";

const DIFFICULTY_OPTIONS = Array.from(
  { length: MAX_DIFFICULTY - MIN_DIFFICULTY + 1 },
  (_, idx) => MIN_DIFFICULTY + idx,
);

type Props = {
  task: WorkItem;
  checked: boolean;
  disabled?: boolean;
  ownersLabel: string;
  difficulty?: number;
  words: (typeof mission)["en"];
  onToggle: () => void;
  onChangeDifficulty: (raw: string) => void;
};

export function ReviewTask({
  task,
  checked,
  disabled,
  ownersLabel,
  difficulty,
  words,
  onToggle,
  onChangeDifficulty,
}: Props) {
  const hasDiff = validDifficulty(difficulty);
  return (
    <div className={s.taskItem}>
      <Checkbox checked={checked} disabled={disabled} onChange={onToggle}>
        <span>
          {task.title}
          <small>{ownersLabel}</small>
          <span className={s.detail}>{task.detail}</span>
          {task.acceptanceCriteria && (
            <span className={s.criteria}>
              <b>{words.criteria}:</b> {task.acceptanceCriteria}
            </span>
          )}
        </span>
      </Checkbox>
      <div className={s.taskDifficulty}>
        <span>{words.difficulty}</span>
        <span className={s.diffSelect}>
          <Select
            className={s.compact}
            aria-label={`${words.difficulty} · ${task.title}`}
            disabled={disabled}
            value={hasDiff ? String(difficulty) : ""}
            onChange={onChangeDifficulty}
            options={[
              ...(hasDiff ? [] : [{ value: "", label: words.notSet }]),
              ...DIFFICULTY_OPTIONS.map((n) => ({ value: String(n), label: `${n}/10` })),
            ]}
          />
        </span>
      </div>
    </div>
  );
}
