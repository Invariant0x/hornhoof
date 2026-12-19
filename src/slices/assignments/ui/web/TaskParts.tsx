import type { ReactNode } from "react";
import {
  Bot,
  Calendar,
  CheckCircle2,
  ChevronDown,
  CircleDashed,
  CircleDot,
  CirclePause,
  CircleX,
  UserRound,
  UserRoundPlus,
} from "lucide-react";
import type { Member, WorkItem } from "@contract";
import { CutFrame } from "#controls";
import { dueState, formatDueOn, isDueOn, type Row, type Status } from "./model";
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
  if (!state) return null;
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
  const names = row.owners.map((m) => m.name);
  const label = names.join(", ") || t.unassigned;
  const body = (
    <>
      {row.owners.length ? <Avatar person={row.owners[0]} /> : <UserRoundPlus />}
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

export function Select({
  label,
  value,
  onChange,
  children,
  disabled,
}: {
  label: string;
  value: string;
  onChange: (id: string) => void;
  children: ReactNode;
  disabled?: boolean;
}) {
  return (
    <span className={s.select}>
      <select
        aria-label={label}
        disabled={disabled}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {children}
      </select>
      <ChevronDown />
    </span>
  );
}
