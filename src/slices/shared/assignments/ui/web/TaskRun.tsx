import { useState } from "react";
import { Bot, Download, RotateCw, Smartphone, Users } from "lucide-react";
import { Button, Notice, Field, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { WorkItem } from "@contract";
import { copy } from "./copy";
import { availableAgents, type Index } from "./model";
import s from "./tracker.module.css";

export type Execution = {
  run?: (agentId: string, remark?: string) => void;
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
function downloadHtml(html: string, id: string) {
  const blob = new Blob([html], { type: "text/html;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = "page-" + (id.replace(/[^\w-]+/g, "-").slice(0, 40) || "result") + ".html";
  link.rel = "noopener";
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}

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
  const ready = run && !item.action && (item.status === "active" || item.status === "pending");
  const hasAgent = item.ownerIds.some((id) => index.people.get(id)?.kind === "agent");
  const hasText = !!output && output.text.trim().length > 0;
  const html = output ? wholeHtmlDocument(output.text) : null;
  const showMeeting = !!onMeeting;
  const showPhone = !!onSendToPhone && hasText;
  const showDownload = html !== null;
  return (
    <>
      {output && (
        <section className={s.output} aria-label={t.result}>
          <div>
            <strong>{t.result}</strong>
            <span>{index.people.get(output.agentId)?.name || output.agentId}</span>
            {date && Number.isFinite(date.getTime()) && (
              <time dateTime={date.toISOString()}>
                {date.toLocaleString(language, { dateStyle: "short", timeStyle: "short" })}
              </time>
            )}
          </div>
          <p dir="auto">{output.text}</p>
        </section>
      )}
      {(showMeeting || showPhone || showDownload) && (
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
          {showDownload && html !== null && (
            <Button variant="secondary" onClick={() => downloadHtml(html, item.id)}>
              <Download />
              {t.downloadPage}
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
          {output && !item.repository && (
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
                onClick={() => author && run(author.id, remark.trim())}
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
