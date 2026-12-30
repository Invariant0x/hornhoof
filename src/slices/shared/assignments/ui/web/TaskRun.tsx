import { useState } from "react";
import { Download, MessageSquare, RotateCw, Smartphone } from "lucide-react";
import { Button, Field, Markdown } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { AssignmentsProps, WorkItem } from "@contract";
import { copy } from "./copy";
import { taskChat, type Index } from "./model";
import s from "./tracker.module.css";

export type Execution = Pick<AssignmentsProps, "groups" | "onDiscuss"> & {
  paused?: boolean;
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
  paused,
  onSendToPhone,
  onReturn,
  groups,
  onDiscuss,
}: Execution & { item: WorkItem; index: Index; onReturn?: (remark: string) => Promise<boolean> }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const { output } = item;
  // A remark belongs to the result it was written under: a new result starts with an empty one.
  const [written, write] = useState({ at: 0, text: "" });
  const remark = written.at === output?.at ? written.text : "";
  const date = output && new Date(output.at);
  // A result of an agent goes back with a remark while its task is open.
  const returns =
    onReturn && output && index.people.get(output.agentId)?.kind === "agent" &&
    (item.status === "active" || item.status === "pending");
  const hasText = !!output && output.text.trim().length > 0;
  const html = output ? wholeHtmlDocument(output.text) : null;
  const showPhone = !!onSendToPhone && hasText;
  const chat = onDiscuss && taskChat(item, index, groups);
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
      {(chat || showPhone) && (
        <div className={s.askTeam} role="group" aria-label={t.taskActions}>
          {chat && (
            <Button variant="secondary" onClick={() => onDiscuss?.(chat)}>
              <MessageSquare />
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
      {returns && (
        <div className={s.run}>
          <Field
            multiline
            className={s.withoutReview}
            label={t.remark}
            rows={2}
            value={remark}
            maxLength={1000}
            disabled={paused}
            onChange={(e) => write({ at: output.at, text: e.target.value })}
          />
          <Button
            variant="secondary"
            disabled={paused || !remark.trim()}
            onClick={async () => {
              if (await onReturn(remark.trim())) write({ at: 0, text: "" });
            }}
          >
            <RotateCw />
            {t.giveBack}
          </Button>
        </div>
      )}
    </>
  );
}
