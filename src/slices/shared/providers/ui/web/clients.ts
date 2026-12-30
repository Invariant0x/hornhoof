import { useEffect, useRef, useState } from "react";
import type { ClientUpdates, ClientVersion } from "@contract";
import { api, apiCode } from "#api";

// F94: the client of `contract/clients.json`. Both requests are the captain's only.

type Versions = { clients?: unknown };
export type ClientPorts = { versions: () => Promise<Versions>; update: () => Promise<unknown> };
export type ClientView = Omit<ClientUpdates, "update">;

/** How soon the server is asked again: while it downloads, and otherwise. */
export const CLIENT_POLL = { downloading: 2000, idle: 60_000 } as const;

const rows = (value: unknown): ClientVersion[] =>
  Array.isArray(value) ? value.filter((row): row is ClientVersion => typeof row?.client === "string") : [];
/** Where an accepted press stands by the server's answer; `undefined`: the terminal is opened anew. */
function phaseAfter(row: ClientVersion | undefined) {
  if (row?.state === "failed") return "failed" as const;
  return row?.state === "downloading" ? ("downloading" as const) : undefined;
}

/**
 * Keeps the versions fresh and follows one press of the update button to its end: downloaded, or failed. The
 * command is sent once per press, its end is only read.
 */
export function followClients(ports: ClientPorts, show: (view: ClientView) => void) {
  let view: ClientView = { clients: [], restarts: 0 };
  let timer: ReturnType<typeof setTimeout> | undefined;
  let alive = true;
  // A later press or read makes the answer of an earlier one stale.
  let turn = 0;

  function set(next: Partial<ClientView>) {
    view = { ...view, ...next };
    show(view);
  }
  function wait() {
    clearTimeout(timer);
    if (!alive) return;
    const phase = view.pressed?.phase;
    const ms = phase === "downloading" ? CLIENT_POLL.downloading : CLIENT_POLL.idle;
    timer = setTimeout(() => void read(), ms);
  }
  async function read() {
    const mine = (turn += 1);
    let answer: Versions | undefined;
    try {
      answer = await ports.versions();
    } catch {
      // Not the owner, an older server, a lost link: nothing new to show.
    }
    if (!alive || mine !== turn) return;
    if (answer) {
      const clients = rows(answer.clients);
      let { pressed, restarts } = view;
      if (pressed && pressed.phase !== "failed") {
        const { client } = pressed;
        const phase = phaseAfter(clients.find((c) => c.client === client));
        pressed = phase && { client, phase };
        if (!phase) restarts += 1;
      }
      set({ clients, pressed, restarts });
    }
    wait();
  }
  async function send(client: ClientVersion["client"]) {
    const mine = (turn += 1);
    let code: string | undefined;
    try {
      await ports.update();
    } catch (error) {
      code = apiCode(error) ?? "lost";
    }
    if (!alive || mine !== turn) return;
    // `client_update_busy`: it is being downloaded already, and that download is followed the same way.
    if (code && code !== "client_update_busy") {
      set({ pressed: code === "agent_without_client" ? undefined : { client, phase: "failed" } });
      return wait();
    }
    await read();
  }
  void read();
  return {
    press(client: ClientVersion["client"]) {
      if (!alive) return;
      clearTimeout(timer);
      set({ pressed: { client, phase: "downloading" } });
      void send(client);
    },
    stop() {
      alive = false;
      clearTimeout(timer);
    },
  };
}

/** The versions of the installation at `base` and the update of `agentId`'s client. `enabled`: the captain. */
export function useClientUpdates(base: string, agentId: string, enabled: boolean): ClientUpdates | undefined {
  const key = enabled ? base + "\n" + agentId : "";
  const [state, set] = useState<{ key: string; view: ClientView }>();
  const follower = useRef<ReturnType<typeof followClients>>(undefined);
  useEffect(() => {
    if (!key) return;
    const controller = new AbortController();
    const { signal } = controller;
    follower.current = followClients(
      {
        versions: () => api<Versions>(base + "/client-versions", { signal }),
        update: () => api<unknown>(base + "/update-client", { method: "POST", body: JSON.stringify({ agentId }), signal }),
      },
      (view) => set({ key, view }),
    );
    return () => {
      follower.current?.stop();
      controller.abort();
    };
  }, [key, base, agentId]);
  if (!key || state?.key !== key) return undefined;
  return { ...state.view, update: (client) => follower.current?.press(client) };
}
