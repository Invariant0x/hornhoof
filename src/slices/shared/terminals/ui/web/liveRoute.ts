import { api } from "#api";
import type { LiveRequest } from "./live";

/**
 * How the live terminal reaches a machine: the provider API of that installation. Built once, outside React.
 * The common api keeps the server's own code (`connection_stale`, `duplicate_input`) and status; no retries.
 */
export const createSendLive =
  (backend: (machineId?: string) => string): LiveRequest =>
  (who, body, signal, options) =>
    // keepalive: a detach on pagehide/reload must reach the server.
    api(backend(who.machineId) + "/session", { method: "POST", body: JSON.stringify(body), signal, keepalive: options?.keepalive });
