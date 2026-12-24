import { api, ApiError, apiWrite } from "#api";
import type { Directory, Receipt } from "@contract";
import { resolveBinding } from "./delivery";

const ENDPOINT = "/api/shared/inbox/";

type Sent = { deliveryState: string; responseText?: string };

/** A member's letter to their own agent. The server answers it, and takes who wrote and in which conversation
 *  from the session: the page only asks until the answer is there. */
export async function writeToOwnAgent(
  directory: Directory,
  agentId: string,
  text: string,
  requestId: string,
  told?: (receipt: Receipt) => void,
  pause = 2000,
): Promise<string> {
  const { binding } = resolveBinding(directory, agentId);
  const box = ENDPOINT + encodeURIComponent(agentId);
  await apiWrite(box + "/send", { method: "POST", body: JSON.stringify({ id: requestId, text, binding }) });
  // In the box, not at the agent yet: the clock.
  told?.("deferred");
  for (;;) {
    await new Promise((done) => setTimeout(done, pause));
    // The letter is taken: a sleeping phone or a restarting server is asked again, only a refusal ends the wait.
    const letter = await api<Sent>(box + "/letters/" + encodeURIComponent(requestId)).catch((error: unknown) => {
      if (error instanceof ApiError && error.status < 500) throw error;
    });
    if (!letter) continue;
    if (letter.deliveryState === "abandoned") throw new Error("abandoned");
    if (letter.deliveryState === "completed") {
      told?.("read");
      return letter.responseText ?? "";
    }
  }
}
