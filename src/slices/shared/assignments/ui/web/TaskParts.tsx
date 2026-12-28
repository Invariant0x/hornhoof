import {
  Bot,
  Calendar,
  CheckCircle2,
  ChevronDown,
  ChevronsUp,
  CircleDashed,
  CircleDot,
  CirclePause,
  CircleX,
  UserRound,
  UserRoundPlus,
} from "lucide-react";
import type { Member, WorkItem } from "@contract";
import { CutFrame, Select } from "#controls";
import { AcceptedSummary } from "./AcceptancePanel";
import {
  dueState,
  formatDueOn,
  isDifficulty,
  isDueOn,
  MAX_DIFFICULTY,
  MIN_DIFFICULTY,
  type Index,
  type Row,
  type Status,
} from "./model";
import { useCopy, useLocale } from "#locale";
import { copy } from "./copy";
import s from "./tracker.module.css";

const statusIcons = {
  pending: CircleDashed,
  active: CircleDot,
  blocked: CirclePause,
  done: CheckCircle2,
  cancelled: CircleX,
  "handed-off": UserRoundPlus,
};
export function State({ status, count }: { status: Status; count?: number }) {
  const t = useCopy(copy);
  const Icon = statusIcons[status];
  return (
    <span className={s.state} data-status={status}>
      <Icon />
      {t.states[status]}
      {count != null && <b>{count}</b>}
    </span>
  );
}
export function Due({
  item,
  today,
  detailed = false,
}: {
  item: Pick<WorkItem, "dueOn" | "status">;
  today: string;
  detailed?: boolean;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  if (!isDueOn(item.dueOn)) return null;
  const state = dueState(item, today);
  const full = formatDueOn(item.dueOn, language, today, true);
  const compact = formatDueOn(item.dueOn, language, today, false);
  const title =
    state === "overdue"
      ? `${t.dueDate}: ${full} · ${t.overdue}`
      : state === "today"
        ? `${t.dueDate}: ${full} · ${t.dueToday}`
        : `${t.dueDate}: ${full}`;
  if (detailed) {
    return (
      <p className={s.dueDetail} data-due={state}>
        <Calendar aria-hidden />
        <span>
          {t.dueDate}: <time dateTime={item.dueOn}>{full}</time>
          {state === "overdue" ? ` · ${t.overdue}` : state === "today" ? ` · ${t.dueToday}` : ""}
        </span>
      </p>
    );
  }
  return (
    <span className={s.due} data-due={state} title={title}>
      <Calendar aria-hidden />
      {state === "overdue" ? (
        <>
          {t.overdue} · <time dateTime={item.dueOn}>{compact}</time>
        </>
      ) : state === "today" ? (
        <time dateTime={item.dueOn}>{t.dueToday}</time>
      ) : (
        <time dateTime={item.dueOn}>{compact}</time>
      )}
    </span>
  );
}
export function Avatar({ person }: { person?: Member }) {
  const Icon = person?.kind === "agent" ? Bot : UserRound;
  return (
    <span className={s.avatar} data-kind={person?.kind} aria-hidden="true">
      <Icon />
    </span>
  );
}
export function Who({ row, assign }: { row: Row; assign?: (item: WorkItem) => void }) {
  const t = useCopy(copy);
  const { output, status } = row.item;
  // Whoever did it and left the crew is on no list any more: the result has their name.
  const left = !row.owners.length && status === "done" ? output?.name : undefined;
  const names = left ? [left] : row.owners.map((m) => m.name);
  const label = names.join(", ") || t.unassigned;
  const body = (
    <>
      {names.length ? <Avatar person={row.owners[0]} /> : <UserRoundPlus />}
      <span>{names.length ? names.slice(0, 2).join(", ") : assign ? t.assign : label}</span>
      {names.length > 2 && <small>+{names.length - 2}</small>}
    </>
  );
  return assign ? (
    <CutFrame
      as="button"
      type="button"
      className={s.who}
      title={label}
      aria-label={t.assignees + " · " + row.item.title + " · " + label}
      onClick={() => assign(row.item)}
    >
      {body}
      <ChevronDown />
    </CutFrame>
  ) : (
    <span title={label} className={s.who}>
      {body}
    </span>
  );
}

export function DifficultyBadge({ difficulty }: { difficulty?: number }) {
  const t = useCopy(copy);
  if (!isDifficulty(difficulty)) return null;
  const label = `${t.difficulty}: ${difficulty}/10`;
  return (
    <span className={s.difficulty} title={label} aria-label={label}>
      {difficulty}/10
    </span>
  );
}

export function DifficultySelect({
  value,
  onChange,
}: {
  value?: number;
  onChange: (next: number | undefined) => void;
}) {
  const t = useCopy(copy);
  return (
    <label>
      {t.difficulty}
      <Select
        aria-label={t.difficulty}
        value={value !== undefined ? String(value) : ""}
        onChange={(v) => onChange(v ? Number(v) : undefined)}
        options={[
          { value: "", label: t.notSet },
          ...Array.from({ length: MAX_DIFFICULTY - MIN_DIFFICULTY + 1 }, (_, idx) => {
            const n = MIN_DIFFICULTY + idx;
            return { value: String(n), label: `${n}/10` };
          }),
        ]}
      />
    </label>
  );
}

export function TaskMeta({
  item,
  today,
  index,
}: {
  item: WorkItem;
  today: string;
  index: Index;
}) {
  const t = useCopy(copy);
  return (
    <>
      {(item.priority === "high" || item.difficulty !== undefined) && (
        <div className={s.metaBadges}>
          {item.priority === "high" && (
            <p className={s.attention}>
              <ChevronsUp />
              {t.highPriority}
            </p>
          )}
          <DifficultyBadge difficulty={item.difficulty} />
        </div>
      )}
      <Due item={item} today={today} detailed />
      {item.detail && <p className={s.body}>{item.detail}</p>}
      {item.acceptanceCriteria && (
        <div className={s.criteria}>
          <b>{t.criteria}</b>
          <p dir="auto">{item.acceptanceCriteria}</p>
        </div>
      )}
      {item.acceptance && <AcceptedSummary acceptance={item.acceptance} index={index} />}
    </>
  );
}
