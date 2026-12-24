import { api } from "#api";

/** «Запустить» (and «Вернуть», with its remark): puts the task's letter; the turn and its result are the server's. */
export async function runTask(taskId: string, agentId: string, remark?: string): Promise<void> {
  await api(`/api/shared/task-turns/${encodeURIComponent(taskId)}/run`, {
    method: "POST",
    body: JSON.stringify({ agentId, remark }),
  });
}
