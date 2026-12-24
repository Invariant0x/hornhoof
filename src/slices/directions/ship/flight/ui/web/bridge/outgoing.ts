// One outgoing line of the small chat and what the host tells of it. A letter that did not go stays where it was written,
// and why is said beside it, never as anybody's line.
import type { Receipt } from "@contract";
import type { Transcript } from "./communications";
import { tr } from "./labels";

/** Read is never taken back to delivered. */
export const upgraded = (before: Receipt | undefined, told: Receipt): Receipt => (before === "read" ? before : told);

/** The letter is in the box although the call failed: keep its line and send nothing again. */
export const wasSaved = (error: unknown) => (error as { saved?: unknown } | null | undefined)?.saved === true;

/** Why a letter did not go: never empty, so that nothing happens silently. */
export function refusal(error: unknown) {
  const code = (error as { code?: unknown } | null | undefined)?.code;
  if (code === "media_too_large") return tr("Файл слишком большой.");
  if (code === "quota_exceeded") return tr("Для файла не осталось места.");
  if (code === "noSubscription") return tr("Подключите подписку в разделе «Команда».");
  if (code === "paused") return tr("Процессы остановлены, капитан.");
  if (code === "unavailable") return tr("Машина или подписка сейчас недоступна.");
  if (code === "noAccess") return tr("Писать этому агенту может только владелец проекта.");
  return tr("Сообщение не отправлено.");
}

export type Log = { transcript: () => Transcript; add: (next: Transcript) => void; alive: () => boolean };

/** The receipt may be told before the line is in the log, or after the reply: either way it lands on this line. */
export function outgoing(log: Log) {
  let receipt: Receipt | undefined;
  let line: Transcript[number] | undefined;
  const told = (next: Receipt) => {
    receipt = upgraded(receipt, next);
    if (!line || line.receipt === receipt || !log.alive()) return;
    const lines = log.transcript();
    if (!lines.includes(line)) return;
    const marked = { ...line, receipt };
    log.add(lines.map((l) => (l === line ? marked : l)));
    line = marked;
  };
  /** Puts your line, and what came after it, at the end of the log. */
  const put = (body: string, ...after: Transcript) => {
    line = { who: "me", body, at: Date.now(), ...(receipt ? { receipt } : {}) };
    log.add([...log.transcript().slice(-58), line, ...after]);
  };
  /** Takes your line off again: the letter was not saved. */
  const drop = () => log.add(log.transcript().filter((l) => l !== line));
  return { told, put, drop };
}
