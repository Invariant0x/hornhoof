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
    // Закрытие сессии при pagehide/перезагрузке должно дойти до сервера: keepalive нужен только для detach.
    // Идём напрямую через общий api, чтобы сохранить ApiError и status (в том числе 409). Повторов нет.
    if (options?.keepalive === true && body.action === "detach") {
      return api(url, { method: "POST", body: JSON.stringify(body), signal, keepalive: true });
    }
    // The host client rewords a refusal for people; typing needs the server's own code
    // (`connection_stale`, `duplicate_input`), so it goes through the common api too.
    if (body.action === "input") return api(url, { method: "POST", body: JSON.stringify(body), signal });
    return request(url, body, signal);
  };
