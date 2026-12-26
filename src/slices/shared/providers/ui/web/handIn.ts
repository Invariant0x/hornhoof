import { apiWrite } from "#api";
import type { HandIn, WorkItem } from "@contract";
import type { Copy } from "#locale";
import { endpoint } from "./client";
import { parseHandIn } from "./handInShape";
import { language } from "./wording";

/**
 * F91: the owner takes a task's work in again, by the chosen task and without a letter. The agent is the one whose
 * turn gave the result; without one nothing is asked. The server's answer is checked field by field.
 */
const TIMEOUT_MS = 60_000;
const words: Copy<{ noAssignee: string; badAnswer: string }> = {
  en: { noAssignee: "The task has no assignee.", badAnswer: "The server's answer could not be read." },
  ru: { noAssignee: "У задачи нет исполнителя.", badAnswer: "Ответ сервера не удалось прочитать." },
  "pt-BR": {
    noAssignee: "A tarefa não tem responsável.",
    badAnswer: "Não foi possível ler a resposta do servidor.",
  },
};

const record = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** The agent whose turn gave the task's result: its work is the one handed in (fork-f07; not ownerIds[0]). */
export function assigneeOf(task: WorkItem): string | undefined {
  const id = task.output?.agentId;
  return typeof id === "string" && id.trim() ? id : undefined;
}

/** Take the task's work in again; the server's refusal stays its ApiError, an abort ends the request. */
export async function retryHandIn(task: WorkItem, signal?: AbortSignal): Promise<HandIn> {
  const said = words[language()];
  const agentId = assigneeOf(task);
  if (!agentId) throw new Error(said.noAssignee);
  const timeout = AbortSignal.timeout(TIMEOUT_MS);
  const reply = await apiWrite<unknown>(endpoint + "/hand-in-again", {
    method: "POST",
    body: JSON.stringify({ taskId: task.id, agentId }),
    signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
  });
  const handIn = record(reply) ? parseHandIn(reply.handIn) : undefined;
  if (!handIn) throw new Error(said.badAnswer);
  return handIn;
}
