import { errorStatus } from "./input";
import type { LiveBody } from "./live";

export type AttachBody = Omit<LiveBody, "expectedProfile" | "agentId">;
/**
 * Attach asking for the lane (`start`). A server installed before `start` refuses unknown fields (400):
 * this view then sends the same attach without it, and never asks again — the screen still shows the lane.
 */
export async function attachAsking(call: (body: AttachBody) => Promise<unknown>, body: AttachBody, asking: { start: boolean }) {
  if (!asking.start) return call(body);
  try {
    return await call({ ...body, start: true });
  } catch (error) {
    if (errorStatus(error) !== 400) throw error;
    asking.start = false;
    return call(body);
  }
}
