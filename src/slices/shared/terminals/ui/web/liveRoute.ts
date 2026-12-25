import { api } from "#api";
import type { LiveRequest } from "./live";

/** What the live terminal needs from the host: where a machine's provider API is, and how the provider client posts to it. */
export type LivePorts = {
  backend: (machineId?: string) => string;
  request: (url: string, body: unknown, signal?: AbortSignal) => Promise<unknown>;
};

/** How the live terminal reaches a machine: the provider API of that installation. Built once, outside React. */
export const createSendLive =
  ({ backend, request }: LivePorts): LiveRequest =>
  (who, body, signal, options) => {
    const url = backend(who.machineId) + "/session";
    // Closing on pagehide/reload must reach the server: keepalive is needed only for detach.
    // Goes through the shared api to keep ApiError and status (including 409). No retries.
    if (options?.keepalive === true && body.action === "detach") {
      return api(url, { method: "POST", body: JSON.stringify(body), signal, keepalive: true });
    }
    // The host client rewords a refusal for people; typing needs the server's own code
    // (`connection_stale`, `duplicate_input`), so it goes through the common api too.
    if (body.action === "input") return api(url, { method: "POST", body: JSON.stringify(body), signal });
    return request(url, body, signal);
  };
