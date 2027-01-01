import { api, ApiError, apiCode } from "#api";
import type { Assignment, Phase, Screen, Size, TerminalChannel, TerminalFrame, TerminalInput } from "./session";
import { createInput, errorStatus } from "./input";

/** A request to `/api/shared/terminals/{path}`. */
export type TerminalRequest = (path: string, init?: RequestInit) => Promise<unknown>;
export const terminalRequest: TerminalRequest = (path, init) => api("/api/shared/terminals/" + path, init);

const post = (body: unknown) => ({ method: "POST", body: JSON.stringify(body) });

/** What `GET {agent}` tells: what the agent's card shows. */
type About = { state?: string; why?: string; said?: string; model?: string; effort?: string; mayType?: boolean };
/** What a view has to show since the number asked for. */
type Seen = { n: number; data?: string; agent: { state: string; why?: string; said?: string } };

export function phaseOf(state: string | undefined, why?: string): Phase {
  // At a limit and at an ended subscription too the screen takes keys: the client may offer a choice there.
  if (why === "sign_in" || why === "question" || why === "limit" || why === "account") return "owner-action";
  if (why === "client") return "stopped";
  return state === "at_work" || state === "at_rest" ? "live" : "starting";
}

/** The terminal of one agent: a view is opened, read until it is closed and opened anew when the server dropped it. */
export function createLiveChannel(request: TerminalRequest = terminalRequest, { backoffMs = 500, maxBackoffMs = 15_000, requestTimeoutMs = 70_000 } = {}) {
  return (assignment: Assignment): TerminalChannel => ({
    assignment,
    attach(initialSize: Size, receive: (frame: TerminalFrame) => void) {
      const agent = encodeURIComponent(assignment.memberId);
      const controller = new AbortController();
      let alive = true;
      let view: string | undefined;
      let size = initialSize;
      let screen: Screen = { write: false };
      let shown = "";
      let wake: (() => void) | undefined;

      const emit = (frame: TerminalFrame) => {
        if (alive) receive(frame);
      };
      // One request, ended by a timer of its own; a read also ends with the channel.
      async function call(path: string, init: RequestInit = {}, cut = false) {
        const own = new AbortController();
        const stop = () => own.abort();
        if (cut) controller.signal.addEventListener("abort", stop);
        const timer = setTimeout(stop, requestTimeoutMs);
        try {
          return await request(path, { ...init, signal: own.signal });
        } finally {
          clearTimeout(timer);
          controller.signal.removeEventListener("abort", stop);
        }
      }
      const close = (name: string) => {
        // keepalive: the close on pagehide must reach the server.
        void Promise.resolve(request(`${agent}/view/${name}`, { method: "DELETE", keepalive: true })).catch(() => {});
      };
      const resize = () => call(`${agent}/view/${view}/size`, post(size)).catch(() => {});

      function show(state: string | undefined, next: Screen) {
        screen = next;
        const phase = phaseOf(state, next.why);
        const key = [phase, next.write, next.model, next.effort, next.why, next.said].join("|");
        if (key === shown) return;
        shown = key;
        emit({ type: "mirror", state: phase, screen: next });
      }

      const input = createInput({
        allowed: () => alive && !!view && screen.write,
        send: (keys) => call(`${agent}/view/${view}/keys`, post({ keys })),
        delivered: () => emit({ type: "input", state: "delivered" }),
        refused: (state) => emit({ type: "input", state }),
      });

      async function open() {
        const asked = size;
        const opened = (await call(`${agent}/view`, post(asked))) as { view: string; mayType: boolean };
        // Opening declares the agent anew: only now is the model the one at work.
        const about = (await call(agent)) as About;
        if (!alive) return close(opened.view);
        view = opened.view;
        shown = "";
        show(about.state, { write: opened.mayType, model: about.model, effort: about.effort, why: about.why, said: about.said });
        if (size !== asked) void resize();
      }

      async function main() {
        let attempt = 0;
        let after = 0;
        let drawn = false;
        while (alive) {
          try {
            if (!view) {
              await open();
              after = 0;
              continue;
            }
            const seen = (await call(`${agent}/view/${view}?after=${after}&wait=25000`, {}, true)) as Seen;
            if (!alive) return;
            // A pause, a new declaration or a reset shut the terminal: only a new view opens it.
            if (seen.agent.state === "shut" && !seen.agent.why) {
              close(view);
              throw new ApiError(404, "unknown_view");
            }
            attempt = 0;
            if (drawn && !after) emit({ type: "reset" });
            after = seen.n;
            show(seen.agent.state, { write: screen.write, model: screen.model, effort: screen.effort, why: seen.agent.why, said: seen.agent.said });
            if (seen.data) {
              drawn = true;
              emit({ type: "data", data: seen.data });
            }
          } catch (error) {
            if (!alive) return;
            const status = errorStatus(error);
            const why = apiCode(error) ?? (error instanceof Error ? error.message : "");
            // The view is gone (idle, a core or a client started anew): another one, at once. Only a view that was
            // gone before it was ever read is waited for the next time.
            if (status === 404 && why === "unknown_view") {
              view = undefined;
              if (after || !attempt++) continue;
            } else if (status === 400 || status === 401 || status === 403 || status === 404) {
              emit({ type: "refused" });
              return;
            } else if (status === 409 || status === 422) {
              emit({ type: "mirror", state: "unavailable", screen: { write: false, why } });
              return;
            }
            shown = "";
            emit({ type: "reconnecting", attempt: ++attempt });
            await new Promise<void>((resolve) => {
              wake = resolve;
              setTimeout(resolve, Math.min(maxBackoffMs, backoffMs * 2 ** (attempt - 1)));
            });
          }
        }
      }

      function finish() {
        if (!alive) return;
        alive = false;
        if (typeof window !== "undefined") window.removeEventListener?.("pagehide", finish);
        if (typeof document !== "undefined") document.removeEventListener?.("freeze", finish);
        controller.abort();
        wake?.();
        if (view) close(view);
      }
      if (typeof window !== "undefined") window.addEventListener?.("pagehide", finish);
      if (typeof document !== "undefined") document.addEventListener?.("freeze", finish);
      void main();

      return {
        send(frame: TerminalInput) {
          if (!alive) return;
          if (frame.type === "input") return input.type(frame.data);
          if (frame.cols === size.cols && frame.rows === size.rows) return;
          size = { cols: frame.cols, rows: frame.rows };
          if (view) void resize();
        },
        dispose: finish,
      };
    },
  });
}

/** What the agent works on, for its card. */
export async function terminalFacts(agentId: string, signal?: AbortSignal) {
  const { model, effort } = (await terminalRequest(encodeURIComponent(agentId), { signal })) as About;
  return { model, effort };
}

/** A file of the chat, laid beside the agent's work; answers with its path there. */
export async function layFile(agentId: string, file: string, request: TerminalRequest = terminalRequest) {
  return ((await request(encodeURIComponent(agentId) + "/file", post({ file }))) as { path: string }).path;
}
