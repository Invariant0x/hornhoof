import { api } from "#api";

/** «Слить» or «Оставить веткой» about the approved commit the card shows; the server writes it. */
export async function postDecision(taskId: string, value: "merge" | "keep", head: string): Promise<void> {
  await api(`/api/shared/assignments/${encodeURIComponent(taskId)}/decide`, {
    method: "POST",
    body: JSON.stringify({ value, head }),
  });
}
