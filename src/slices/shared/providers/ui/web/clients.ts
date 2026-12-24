import { useEffect, useRef, useState } from "react";
import type { ClientLine, ClientUpdates, ClientVersion } from "@contract";
import { api, apiCode } from "#api";

// F94: the client of `contract/clients.json`. Both requests are the local owner's only.

type Versions = { clients?: unknown; line?: unknown };
export type ClientPorts = { versions: () => Promise<Versions>; update: () => Promise<unknown> };
export type ClientView = Omit<ClientUpdates, "update">;

/** How soon the server is asked again: while it downloads, while the agent's turn runs, and otherwise. */
export const CLIENT_POLL = { downloading: 2000, after_turn: 10_000, idle: 60_000 } as const;

const rows = (value: unknown): ClientVersion[] =>
  Array.isArray(value) ? value.filter((row): row is ClientVersion => typeof row?.client === "string") : [];
const running = (value: unknown): ClientLine | null => {
  const line = value as Partial<ClientLine> | null | undefined;
  return typeof line?.client === "string" && typeof line.version === "string" ? (line as ClientLine) : null;
};

/** Where an accepted press stands by the server's answer; `undefined`: the line can be opened on the new version. */
function phaseAfter(row: ClientVersion | undefined, line: ClientLine | null) {
  if (row?.state === "failed") return "failed" as const;
  if (row?.state === "downloading") return "downloading" as const;
  return line && line.client === row?.client && line.version !== row.inUse ? ("after_turn" as const) : undefined;
}

/**
 * Keeps the versions fresh and follows one press of the update button to its end: the line restarted, or the
 * update failed. The command is sent once per press, its end is only read. An update nobody pressed changes what
 * is shown, and opens the line anew once the one seen on an older version is gone or runs the new one.
 */
export function followClients(ports: ClientPorts, show: (view: ClientView) => void) {
  let view: ClientView = { clients: [], line: null, restarts: 0 };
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
    const ms = phase === "downloading" || phase === "after_turn" ? CLIENT_POLL[phase] : CLIENT_POLL.idle;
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
      const line = running(answer.line);
      let { pressed, restarts } = view;
      const was = view.line;
      const older = was && clients.find((c) => c.client === was.client && c.inUse !== was.version);
      if (pressed && pressed.phase !== "failed") {
        const { client } = pressed;
        const phase = phaseAfter(clients.find((c) => c.client === client), line);
        pressed = phase && { client, phase };
        if (!phase) restarts += 1;
      } else if (older && !phaseAfter(older, line)) restarts += 1;
      set({ clients, line, pressed, restarts });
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

/** The versions of the installation at `base` and the update of `agentId`'s client. `enabled`: the local owner. */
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
        versions: () => api<Versions>(base + "/client-versions?agentId=" + encodeURIComponent(agentId), { signal }),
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
