import { api } from "#api";

/** The owner removes an agent from the crew on the server. A repeat with any request id changes nothing.
 * F76: `successor` is the next first officer, when the first officer goes. */
export async function exclude(
  memberId: string,
  requestId: string,
  successor?: string,
): Promise<void> {
  await api("/api/shared/crew/exclude", {
    method: "POST",
    body: JSON.stringify({ memberId, requestId, successor }),
  });
}
