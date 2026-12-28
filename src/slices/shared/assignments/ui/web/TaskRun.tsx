import { useState } from "react";
import { Bot, Download, RotateCw, Smartphone, Users } from "lucide-react";
import { Button, Notice, Field, Select, Markdown } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { WorkItem } from "@contract";
import { copy } from "./copy";
import { availableAgents, type Index, agentsTurn } from "./model";
import s from "./tracker.module.css";

export type Execution = {
  /** Whether the server took it. */
  run?: (agentId: string, remark?: string) => Promise<boolean>;
  runningTask?: string;
  failure?: string;
  paused?: boolean;
  onMeeting?: (item: WorkItem) => void;
  onSendToPhone?: (item: WorkItem) => void;
};

const FENCE = "`".repeat(3);
const fenced = new RegExp("^" + FENCE + "html[ \\t]*\\r?\\n([\\s\\S]*?)\\r?\\n" + FENCE + "$", "i");
const document_ = /^(?:<!doctype\s+html[^>]*>\s*)?<html[\s>][\s\S]*<\/html>$/i;

// Returns the HTML source only when the whole result is one complete document:
// either a single fenced html block or the bare document itself.
// The source is never rendered, injected or executed here.
export function wholeHtmlDocument(text: string): string | null {
  const trimmed = text.trim();
  const match = fenced.exec(trimmed);
  const candidate = (match?.[1] ?? trimmed).trim();
  if (match && candidate.includes(FENCE)) return null;
  return document_.test(candidate) ? candidate : null;
}

// Runs only from an explicit click. The file is saved, never opened.
function download(text: string, type: string, name: string) {
  const url = URL.createObjectURL(new Blob([text], { type: type + ";charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.rel = "noopener";
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}

/** The task's own title as a file name, without what a file system refuses. */
export const fileName = (title: string) =>
  title
    // eslint-disable-next-line no-control-regex
    .replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ")
    .trim()
    .slice(0, 80) || "result";

// A whole page is saved as the page it is, anything else as the text the card shows.
const save = (title: string, text: string, html: string | null) =>
  html === null
    ? download(text, "text/markdown", fileName(title) + ".md")
    : download(html, "text/html", fileName(title) + ".html");

export default function TaskRun({
  item,
  index,
  run,
  runningTask,
  paused,
  failure,
  onMeeting,
  onSendToPhone,
}: Execution & { item: WorkItem; index: Index }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const { output } = item;
  const agents = availableAgents(item, index);
  const [choice, choose] = useState("");
  const agent = choice ? agents.find((m) => m.id === choice) : agents[0];
  const name = agent && (language === "ru" ? "«" + agent.name + "»" : agent.name);
  // A remark belongs to the result it was written under: a new result starts with an empty one.
  const [written, write] = useState({ at: 0, text: "" });
  const remark = written.at === output?.at ? written.text : "";
  const author = agents.find((m) => m.id === output?.agentId) ?? agent;
  const problem = failure;
  const running = runningTask === item.id;
  const disabled = !!runningTask || paused;
  const date = output && new Date(output.at);
  // An agent is at it: nothing to run by hand.
  const atWork = item.status === "active" && agentsTurn(item);
  const ready = run && (item.status === "active" || item.status === "pending") && !atWork;
  const hasAgent = item.ownerIds.some((id) => index.people.get(id)?.kind === "agent");
  const hasText = !!output && output.text.trim().length > 0;
  const html = output ? wholeHtmlDocument(output.text) : null;
  const showMeeting = !!onMeeting;
  const showPhone = !!onSendToPhone && hasText;
  return (
    <>
      {output && (
        <section className={s.output} aria-label={t.result}>
          <div className={s.outputHead}>
            <strong>{t.result}</strong>
            <span>{index.people.get(output.agentId)?.name || output.name || output.agentId}</span>
            {date && Number.isFinite(date.getTime()) && (
              <time dateTime={date.toISOString()}>
                {date.toLocaleString(language, { dateStyle: "short", timeStyle: "short" })}
              </time>
            )}
            {hasText && (
              <Button variant="ghost" aria-label={t.download} title={t.download} onClick={() => save(item.title, output.text, html)}>
                <Download />
                <span>{t.download}</span>
              </Button>
            )}
          </div>
          {/* A bare page is source, not Markdown. */}
          <Markdown text={html === null ? output.text : FENCE + "html\n" + html + "\n" + FENCE} />
        </section>
      )}
      {(showMeeting || showPhone) && (
        <div className={s.askTeam} role="group" aria-label={t.taskActions}>
          {showMeeting && (
            <Button variant="secondary" disabled={paused} onClick={() => onMeeting?.(item)}>
              <Users />
              {t.discuss}
            </Button>
          )}
          {showPhone && (
            <Button variant="secondary" onClick={() => onSendToPhone?.(item)}>
              <Smartphone />
              {t.phone}
            </Button>
          )}
        </div>
      )}
      {problem && (
        <div className={s.runError}>
          <Notice error>{problem}</Notice>
        </div>
      )}
      {running ? (
        <div className={s.runBusy} role="status">
          <Bot />
          {t.executing}
        </div>
      ) : ready && agents.length > 0 ? (
        <div className={s.run}>
          {(agents.length > 1 || !agent) && (
            <Select
              aria-label={t.agent}
              value={agent?.id ?? ""}
              disabled={disabled}
              onChange={choose}
              options={[
                ...(agent ? [] : [{ value: "", label: t.assignee, disabled: true }]),
                ...agents.map((person) => ({ value: person.id, label: `${person.name} · ${index.connection(person)?.name ?? ""}` })),
              ]}
            />
          )}
          <small>
            {t.send}
            {output && " " + t.overwrite}
          </small>
          <Button
            variant={output ? "secondary" : "primary"}
            disabled={!agent || disabled}
            onClick={() => agent && run(agent.id)}
          >
            {output ? <RotateCw /> : <Bot />}
            {agent ? (output ? t.rerun : t.run) + " " + name : t.assignee}
          </Button>
          {output && (
            <>
              <Field
                multiline
                className={s.withoutReview}
                label={t.remark}
                rows={2}
                value={remark}
                maxLength={1000}
                disabled={disabled}
                onChange={(e) => write({ at: output.at, text: e.target.value })}
              />
              <Button
                variant="secondary"
                disabled={!author || disabled || !remark.trim()}
                onClick={async () => {
                  if (author && (await run(author.id, remark.trim()))) write({ at: 0, text: "" });
                }}
              >
                {t.giveBack}
              </Button>
            </>
          )}
        </div>
      ) : ready && hasAgent && !output ? (
        <p className={s.runNote}>{t.unavailable}</p>
      ) : null}
    </>
  );
}
