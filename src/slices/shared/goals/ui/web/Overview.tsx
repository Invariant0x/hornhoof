import { useCopy, useLocale } from "#locale";
import { Button } from "#controls";
import { say } from "#api";
import {
  Activity,
  Bot,
  ChartNoAxesCombined,
  ChevronRight,
  Flag,
  Globe,
  LayoutDashboard,
  ListChecks,
  MessageSquare,
  Target,
  UserRound,
  Users,
} from "lucide-react";
import { normaliseBoard, type Block } from "./display";
import { copy } from "./labels";
import {
  formatReading,
  hasActivity,
  reading,
  summary,
  type GoalProps,
  type Summary,
  type Reading,
  type Status,
  type Task,
} from "./model";
import css from "./overview.module.css";

const icons = {
  overview: LayoutDashboard,
  chart: ChartNoAxesCombined,
  flag: Flag,
  target: Target,
  globe: Globe,
  people: Users,
  pulse: Activity,
};

function Tasks({
  rows,
  data,
  results = false,
}: {
  rows: readonly Task[];
  data: Summary;
  results?: boolean;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  if (!rows.length) return <small>{t.none}</small>;
  return (
    <ul className={css.entries}>
      {rows.map((task) => {
        const output = results ? task.output : undefined;
        const names = [...new Set(output ? [output.agentId] : task.ownerIds)].map(
          (id) => data.members.get(id)?.name || t.unknown,
        );
        const text = output?.text || (task.status === "blocked" ? task.reason && say(task.reason, language) : task.detail);
        const date = output && new Date(output.at);
        return (
          <li key={task.id}>
            <div className={css.name}>
              <strong>{task.title}</strong>
              <span data-state={task.status}>{t[task.status]}</span>
            </div>
            <small>
              {names.join(", ") || t.unassigned}
              {date && Number.isFinite(date.getTime()) && (
                <time dateTime={date.toISOString()}>
                  {" "}
                  · {date.toLocaleString(language, { dateStyle: "short", timeStyle: "short" })}
                </time>
              )}
            </small>
            {text &&
              (output ? (
                <details className={css.result}>
                  <summary>
                    <ChevronRight />
                    {t.output}
                  </summary>
                  <p dir="auto">{text}</p>
                </details>
              ) : (
                <p className={css.body}>{text}</p>
              ))}
          </li>
        );
      })}
    </ul>
  );
}
function Records({ block, data }: { block: Block; data: Summary }) {
  const t = useCopy(copy);
  const { source } = block;
  if (source === "tasks" || source === "results")
    return <Tasks rows={data[source]} data={data} results={source === "results"} />;
  if (source === "active" || source === "blocked" || source === "pending" || source === "done")
    return <Tasks rows={data.groups[source]} data={data} />;
  const groups: {
    label: string;
    rows: readonly Task[];
    reason?: string;
    kind?: "agent" | "human";
  }[] = [];
  if (source === "owners") {
    for (const [id, rows] of data.owners) {
      const member = data.members.get(id);
      groups.push({ label: member?.name || t.unknown, rows, kind: member?.kind });
    }
    const free = data.tasks.filter((task) => !task.ownerIds.length);
    if (block.kind === "group" && free.length) groups.push({ label: t.unassigned, rows: free });
  } else if (source === "subgoals") {
    for (const g of data.subgoals)
      groups.push({ label: g.title, reason: g.reason, rows: data.byGoal.get(g.id) ?? [] });
    const general = data.byGoal.get("");
    if (block.kind === "group" && general?.length) groups.push({ label: t.general, rows: general });
  } else if (source === "status") {
    for (const key of Object.keys(data.groups) as Status[]) {
      const rows = data.groups[key];
      if (rows.length) groups.push({ label: t[key], rows });
    }
  }
  if (!groups.length) return <small>{t.none}</small>;
  return (
    <div className={css.groups}>
      {groups.map(({ label, rows, kind, reason }, i) => {
        const Icon = kind === "agent" ? Bot : kind === "human" ? UserRound : null;
        const heading = (
          <>
            {Icon && <Icon />}
            <b>{label}</b>
            <span>{rows.length}</span>
          </>
        );
        return block.kind === "group" ? (
          <details key={i}>
            <summary>
              <ChevronRight />
              {heading}
            </summary>
            {reason && <p>{reason}</p>}
            <Tasks data={data} rows={rows} />
          </details>
        ) : (
          <div key={i}>
            <div className={css.line}>{heading}</div>
            {reason && <p>{reason}</p>}
          </div>
        );
      })}
    </div>
  );
}

function Metric({ value, block }: { value: Reading; block: Block }) {
  const { language } = useLocale();
  return (
    <div className={css.measure}>
      <strong>{formatReading(value, language)}</strong>
      {value.target !== undefined && (
        <progress
          aria-label={block.title}
          value={Math.max(0, Math.min(value.value, value.target))}
          max={value.target}
        />
      )}
      {value.label && value.label !== block.title && value.label !== block.caption && (
        <small>{value.label}</small>
      )}
    </div>
  );
}

export default function Overview({ goal, board, onTasks, onDiscuss }: GoalProps) {
  const words = useCopy(copy);
  const accepted = normaliseBoard(board);
  if (!goal || !hasActivity(goal)) return null;
  const data = summary(goal);
  const visible = accepted.blocks.flatMap((block) => {
    const measure = reading(block, data);
    if (!measure && (block.kind === "metric" || block.kind === "progress")) return [];
    return [{ block, measure }];
  });
  if (!visible.length) return null;
  const Glyph = icons[accepted.glyph];
  return (
    <section className={css.page} aria-label={accepted.label}>
      <header className={css.heading}>
        <div>
          <small>
            <Glyph aria-hidden />
            {accepted.label}
          </small>
          <h1>{goal.title}</h1>
        </div>
        {(onTasks || onDiscuss) && (
          <div className={css.actions}>
            {onTasks && (
              <Button onClick={onTasks}>
                <ListChecks />
                {words.tasks}
              </Button>
            )}
            {onDiscuss && (
              <Button onClick={onDiscuss}>
                <MessageSquare />
                {words.discuss}
              </Button>
            )}
          </div>
        )}
      </header>
      <div className={css.layout}>
        {visible.map(({ block, measure }) => (
          <section
            key={block.id}
            className={css.block}
            data-size={measure ? "measure" : "records"}
            data-primary={accepted.primary === block.id}
          >
            <h2>{block.title}</h2>
            {block.description && <p className={css.description}>{block.description}</p>}
            {measure ? <Metric value={measure} block={block} /> : <Records data={data} block={block} />}
            {block.caption && <small className={css.caption}>{block.caption}</small>}
          </section>
        ))}
      </div>
    </section>
  );
}
