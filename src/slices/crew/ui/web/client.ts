import { api } from "#api";

/** The owner removes an agent from the crew on the server. A repeat with any request id changes nothing. */
export async function exclude(
  memberId: string,
  requestId: string,
  signal?: AbortSignal,
): Promise<void> {
  await api("/api/workspace/crew/exclude", {
    method: "POST",
    body: JSON.stringify({ memberId, requestId }),
    signal,
  });
}
