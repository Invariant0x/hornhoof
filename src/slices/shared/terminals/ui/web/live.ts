import type { TerminalLaneKind, TerminalLaneState } from "@contract";
import {
  lanes,
  type Assignment,
  type AttachOptions,
  type Screen,
  type Size,
  type TerminalChannel,
  type TerminalFrame,
  type TerminalInput,
} from "./session";
import { attachAsking } from "./attach";
import { createInput, errorStatus } from "./input";
import { createReleases } from "./release";

export type LiveAction = "attach" | "read" | "resize" | "detach" | "input";

/** Request body. Viewing never carries a model or effort: the lane owns them. */
export type LiveBody = Readonly<{
  expectedProfile: string;
  agentId: string;
  action: LiveAction;
  cursor?: number;
  connection?: string;
  cols?: number;
  rows?: number;
  takeover?: true;
  /**
   * `attach` only: opening asks for the agent's lane. The server starts it only for the captain (not paused,
   * own subscription, profile ready), with no model request; a running lane is joined, never doubled.
   */
  start?: true;
  /** `input`: strictly growing within one connection, and the keys as typed (at most 4096 bytes). */
  seq?: number;
  data?: string;
  /** `input` only: the data is a paste; absent for typing. */
  paste?: true;
}>;

export type LiveRequestOptions = Readonly<{
  keepalive?: boolean;
}>;

export type LiveRequest = (
  assignment: Assignment,
  body: Record<string, unknown>,
  signal?: AbortSignal,
  options?: LiveRequestOptions,
) => Promise<unknown>;

export type LiveOptions = Readonly<{
  /** Delay after a read that returned bytes. */
  pollMs?: number;
  /** First and largest delay after empty reads. */
  idlePollMs?: number;
  maxPollMs?: number;
  /** A request with no answer after this long counts as a dropped link. */
  requestTimeoutMs?: number;
  /** Reconnect backoff: first delay, doubled up to the cap. */
  backoffMs?: number;
  maxBackoffMs?: number;
  /** How often the same attach is sent again while the lane is starting or not there yet (about once a second). */
  waitMs?: number;
}>;

export type LiveChannelFactory = (assignment: Assignment, activation?: string) => TerminalChannel;

const kinds: ReadonlySet<string> = new Set<TerminalLaneKind>([
  "plan",
  "claude",
  "kimi",
  "antigravity",
  "api",
  "glm",
  "custom_api",
  "local_model",
]);
/** How long the server holds a console whose window went silent (`VIEWER_IDLE_TTL` of its mirror). */
const heldMs = 15_000;
/** Lane states in which the server serves no frames. */
const ended: ReadonlySet<TerminalLaneState> = new Set(["busy-elsewhere", "revoked", "stopped", "unavailable"]);

type Mirror = {
  state: TerminalLaneState;
  screen: Screen;
  connection?: string;
  cursor?: number;
  data?: string;
};
type Parsed = { ok: true; mirror: Mirror } | { ok: false; kind: "refused" | "retry" };
type Step = { cursor: number; data: boolean; busy: boolean; final: boolean; again: boolean };

const maxCols = 500;
const maxRows = 300;

function clampDimension(value: number, fallback: number, max: number) {
  if (!Number.isFinite(value)) return fallback;
  return Math.max(1, Math.min(max, Math.floor(value)));
}

function normalizeSize(size: Size): Size {
  return { cols: clampDimension(size.cols, 80, maxCols), rows: clampDimension(size.rows, 24, maxRows) };
}

function defaultActivation(assignment: Assignment) {
  const { memberId, subscriptionId, ownerId, provider, machineId, profileId } = assignment;
  return "live:" + JSON.stringify([memberId, subscriptionId, ownerId, provider, machineId, profileId ?? ""]);
}

const integer = (value: unknown, min: number, max: number): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
const text = (value: unknown) => (typeof value === "string" && value.trim() ? value : undefined);
/** A machine code (`cli_missing`, `start_failed`…); anything else is not shown. */
const code = (value: unknown) => (typeof value === "string" && /^[a-z0-9_.-]{1,64}$/.test(value) ? value : undefined);

function parse(raw: unknown, profile: string, agentId: string, kind: string | undefined): Parsed {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return { ok: false, kind: "retry" };
  const r = raw as Record<string, unknown>;
  // Another profile or member, or an answer that is not read-only, is never shown.
  // `write` says whether this viewer may type: true for the captain only, never missing.
  if (r.profileId !== profile || r.agentId !== agentId || typeof r.write !== "boolean")
    return { ok: false, kind: "refused" };
  if (typeof r.kind !== "string" || !kinds.has(r.kind)) return { ok: false, kind: "retry" };
  if (kind !== undefined && r.kind !== kind) return { ok: false, kind: "refused" };
  if (typeof r.state !== "string" || !lanes.has(r.state)) return { ok: false, kind: "retry" };
  if (!integer(r.cols, 1, maxCols) || !integer(r.rows, 1, maxRows) || typeof r.busy !== "boolean")
    return { ok: false, kind: "retry" };
  if (r.historyLines !== undefined && !integer(r.historyLines, 0, 100_000)) return { ok: false, kind: "retry" };
  if (r.cursor !== undefined && !integer(r.cursor, 0, Number.MAX_SAFE_INTEGER)) return { ok: false, kind: "retry" };
  if (r.data !== undefined && typeof r.data !== "string") return { ok: false, kind: "retry" };
  if (r.connection !== undefined && !text(r.connection)) return { ok: false, kind: "retry" };
  return {
    ok: true,
    mirror: {
      state: r.state as TerminalLaneState,
      screen: {
        cols: r.cols,
        rows: r.rows,
        historyLines: (r.historyLines as number | undefined) ?? 0,
        kind: r.kind as TerminalLaneKind,
        model: text(r.model),
        effort: text(r.effort),
        busy: r.busy,
        write: r.write,
        reason: code(r.reason),
        ownerAction: code((r.ownerAction as { kind?: unknown } | null | undefined)?.kind),
      },
      connection: r.connection as string | undefined,
      cursor: r.cursor as number | undefined,
      data: r.data as string | undefined,
    },
  };
}

/** Creates a mirror channel factory backed by a host request adapter.
 * Credentials, URLs and profile resolution stay in the host; this module handles
 * protocol lifecycle, identity checks, resize, reconnect with backoff and teardown. */
export function createLiveChannel(request: LiveRequest, options?: LiveOptions): LiveChannelFactory {
  const pollMs = Math.max(1, Math.floor(options?.pollMs ?? 60));
  const idlePollMs = Math.max(pollMs, Math.floor(options?.idlePollMs ?? 200));
  const maxPollMs = Math.max(idlePollMs, Math.floor(options?.maxPollMs ?? 1000));
  const requestTimeoutMs = Math.max(1, Math.floor(options?.requestTimeoutMs ?? 30_000));
  const backoffMs = Math.max(1, Math.floor(options?.backoffMs ?? 500));
  const maxBackoffMs = Math.max(backoffMs, Math.floor(options?.maxBackoffMs ?? 15_000));
  const waitMs = Math.max(1, Math.floor(options?.waitMs ?? 1000));

  const releases = createReleases();

  return (assignment: Assignment, activation?: string): TerminalChannel => {
    const bound: Assignment = Object.freeze({ ...assignment });
    const token = activation ?? defaultActivation(bound);

    return {
      assignment: bound,
      activation: token,
      attach(initialSize: Size, receive: (frame: TerminalFrame) => void, attachOptions?: AttachOptions) {
        const profile = bound.profileId?.trim() ?? "";
        const agentId = bound.memberId?.trim() ?? "";
        if (!profile || !agentId) {
          receive({ type: "refused" });
          return { send() {}, dispose() {} };
        }

        const consoleKey = JSON.stringify([bound.machineId, profile, agentId]);
        const controller = new AbortController();
        let attaching: Promise<unknown> | undefined;
        let alive = true;
        let kind: string | undefined;
        let connection: string | undefined;
        let sentSize = normalizeSize(initialSize);
        const asking = { start: true };
        let pendingSize = undefined as Size | undefined;
        let wake: (() => void) | undefined;
        let cancel: (() => void) | undefined;
        let wrote = false;
        let lastKey = "";
        let lastScreen: Screen | undefined;
        // Typing: sent in order, once, only into the connection that was open when it was typed.
        let state: TerminalLaneState | undefined;
        let typingOff = false;
        let stale = false;
        // A key went to the console: the next read starts now and the empty-read pause starts over.
        let typed = false;
        let unsent = false;
        function nudge() {
          typed = true;
          wake?.();
        }

        function take() {
          const next = pendingSize;
          pendingSize = undefined;
          return next;
        }

        function emit(frame: TerminalFrame) {
          if (alive) receive(frame);
        }

        // Only the pauses between reads end early (for a resize); backoff does not.
        function sleep(ms: number, interruptible = false) {
          return new Promise<void>((resolve) => {
            const timer = setTimeout(done, ms);
            function done() {
              clearTimeout(timer);
              wake = undefined;
              resolve();
            }
            wake = interruptible ? done : undefined;
            if (!interruptible) cancel = done;
          });
        }

        // One request: aborted with the channel, and by a timer of its own.
        async function call(body: Omit<LiveBody, "expectedProfile" | "agentId">) {
          const own = new AbortController();
          const stop = () => own.abort();
          // An attach is not cut off by closing: its answer names the connection to release.
          if (body.action !== "attach") controller.signal.addEventListener("abort", stop);
          let timedOut = false;
          const timer = setTimeout(() => {
            timedOut = true;
            own.abort();
          }, requestTimeoutMs);
          try {
            return await request(bound, { expectedProfile: profile, agentId, ...body }, own.signal);
          } catch (error) {
            if (timedOut) throw Object.assign(new Error("timeout"), { status: 0 });
            throw error;
          } finally {
            clearTimeout(timer);
            controller.signal.removeEventListener("abort", stop);
          }
        }

        function detach(target = connection) {
          connection = undefined;
          if (!target) return;
          try {
            const sent = Promise.resolve(
              request(
                bound,
                { expectedProfile: profile, agentId, action: "detach", connection: target },
                undefined,
                { keepalive: true },
              ),
            ).catch(() => {});
            releases.add(consoleKey, sent);
            return sent;
          } catch {
            // Teardown is best-effort and must never throw synchronously.
          }
        }

        const mayType = () => !!connection && lastScreen?.write === true && (state === "live" || state === "owner-action") && !typingOff;

        const input = createInput({
          alive: () => alive,
          connection: () => connection,
          allowed: mayType,
          send: (body) => call(body),
          delivered() {
            nudge();
            if (!unsent) return;
            unsent = false;
            emit({ type: "input", state: "delivered" });
          },
          lost() {
            // A refused or paused console already says why nothing goes through.
            if (typingOff || state === "paused") return;
            unsent = true;
            emit({ type: "input", state: "lost" });
          },
          refused(why) {
            if (why === "denied") {
              typingOff = true;
              emit({ type: "input", state: "denied" });
            } else if (why === "paused") {
              // Paused: the console stays, typing waits for the lane to be live again.
              state = "paused";
              lastKey = "";
              if (lastScreen) emit({ type: "mirror", state: "paused", screen: lastScreen });
            } else if (why === "limit") {
              // F45: only a new turn is refused; the console keeps taking keys, and the next one through clears this.
              unsent = true;
              emit({ type: "input", state: "limit" });
            } else {
              stale = true;
              wake?.();
            }
          },
        });

        function finish() {
          alive = false;
          if (attaching) releases.add(consoleKey, attaching);
          unbind();
          controller.abort();
          wake?.();
          cancel?.();
          detach();
        }
        function onPageLeave() {
          if (alive) finish();
        }
        function bind() {
          if (typeof window !== "undefined" && typeof window.addEventListener === "function")
            window.addEventListener("pagehide", onPageLeave);
          if (typeof document !== "undefined" && typeof document.addEventListener === "function")
            document.addEventListener("freeze", onPageLeave);
        }
        function unbind() {
          if (typeof window !== "undefined" && typeof window.removeEventListener === "function")
            window.removeEventListener("pagehide", onPageLeave);
          if (typeof document !== "undefined" && typeof document.removeEventListener === "function")
            document.removeEventListener("freeze", onPageLeave);
        }

        // Announce the state and the confirmed size, once per change.
        function show(m: Mirror) {
          const s = m.screen;
          lastScreen = s;
          state = m.state;
          const key = [m.state, s.cols, s.rows, s.historyLines, s.kind, s.model, s.effort, s.busy, s.write, s.reason, s.ownerAction].join("|");
          if (key === lastKey) return;
          lastKey = key;
          emit({ type: "mirror", state: m.state, screen: s });
        }

        async function exchange(
          body: Omit<LiveBody, "expectedProfile" | "agentId">,
          cursor: number,
        ): Promise<Step | "retry" | "lost" | "final"> {
          let raw: unknown;
          try {
            raw = await call(body);
          } catch (error) {
            if (!alive || controller.signal.aborted) return "final";
            const status = errorStatus(error);
            if (status === 400 || status === 401 || status === 403) {
              // Access ended under an open view (profile changed or removed, member
              // off the crew): the server withdrew the console, say so.
              if (lastScreen) emit({ type: "mirror", state: "revoked", screen: lastScreen });
              else emit({ type: "refused" });
              connection = undefined;
              return "final";
            }
            // The server no longer knows this connection: another view took the
            // console, or it was reaped. Not our link breaking.
            if (status === 404) return "lost";
            return "retry";
          }
          if (!alive) return "final";
          const parsed = parse(raw, profile, agentId, kind);
          if (!parsed.ok) {
            if (parsed.kind === "refused") {
              emit({ type: "refused" });
              return "final";
            }
            return "retry";
          }
          const m = parsed.mirror;
          if (m.connection !== undefined && m.connection !== connection) {
            emit({ type: "refused" });
            return "final";
          }
          // The cursor only moves forward, and only together with bytes.
          if (m.cursor !== undefined && (m.cursor < cursor || (!m.data && m.cursor > cursor))) return "retry";
          if (m.data && (m.cursor === undefined || m.cursor <= cursor)) return "retry";
          show(m);
          if (m.data) {
            wrote = true;
            emit({ type: "data", data: m.data });
          }
          const stop = ended.has(m.state);
          if (stop) connection = undefined;
          return {
            cursor: m.cursor ?? cursor,
            data: !!m.data,
            busy: m.screen.busy,
            final: stop,
            again: m.state === "no-lane",
          };
        }

        /** Attach, then read until the link breaks ("retry"), the lane
         * needs another look ("again") or the server stopped serving ("final"). */
        async function session(takeover: boolean): Promise<"retry" | "lost" | "again" | "final"> {
          const own = releases.wait(consoleKey);
          if (own) {
            await own;
            if (!alive) return "final";
          }
          sentSize = take() ?? sentSize;
          stale = false;
          let raw: unknown;
          try {
            const asked = attachAsking(call, { action: "attach", ...sentSize, ...(takeover ? { takeover: true } : {}) }, asking);
            // Closed while this is in flight: whatever the server answers is still ours to release.
            attaching = asked.then(
              (late) => {
                if (alive) return;
                const answer = parse(late, profile, agentId, undefined);
                if (answer.ok) return detach(answer.mirror.connection);
              },
              () => {},
            );
            raw = await asked;
          } catch (error) {
            if (!alive || controller.signal.aborted) return "final";
            const status = errorStatus(error);
            // 400 is a request the server will never accept (e.g. a damaged profile id): final, not a drop.
            if (status === 400 || status === 401 || status === 403) {
              emit({ type: "refused" });
              return "final";
            }
            if (status === 409) {
              // Someone else holds the lane, unless the server says this connection has no terminal at all.
              const none = (error as { reason?: unknown }).reason === "profile_not_supported";
              const screen = { cols: sentSize.cols, rows: sentSize.rows, historyLines: 0, kind: kind as TerminalLaneKind | undefined, busy: false };
              emit(
                none
                  ? { type: "mirror", state: "unavailable", screen: { ...screen, reason: "profile_not_supported" } }
                  : { type: "mirror", state: "busy-elsewhere", screen },
              );
              return "final";
            }
            return "retry";
          }
          attaching = undefined;
          if (!alive) return "final";
          const parsed = parse(raw, profile, agentId, kind);
          if (!parsed.ok) {
            if (parsed.kind === "refused") {
              emit({ type: "refused" });
              return "final";
            }
            return "retry";
          }
          const first = parsed.mirror;
          kind = first.screen.kind;
          connection = first.connection;
          // A later attach starts with a full redraw.
          if (wrote) {
            emit({ type: "reset" });
            wrote = false;
          }
          show(first);
          let cursor = first.cursor ?? 0;
          if (first.data) {
            wrote = true;
            emit({ type: "data", data: first.data });
          }
          if (ended.has(first.state)) {
            connection = undefined;
            return "final";
          }
          if (!connection) return first.state === "live" ? "retry" : "again";
          let empty = 0;
          while (alive && connection) {
            // The server says this connection is no longer ours: a new view, nothing re-sent.
            if (stale) {
              stale = false;
              return "lost";
            }
            // A paused console keeps its size: the new one waits for the lane to be live again.
            const next = state === "paused" ? undefined : take();
            if (next) {
              // Known at once: a connection lost meanwhile is attached again with this size.
              sentSize = next;
              const result = await exchange(
                { action: "resize", connection, cols: next.cols, rows: next.rows },
                cursor,
              );
              if (typeof result === "string") return result;
              cursor = result.cursor;
              if (result.final) return "final";
              if (state === "paused") pendingSize ??= next;
              empty = 0;
              continue;
            }
            const result = await exchange({ action: "read", connection, cursor }, cursor);
            if (typeof result === "string") return result;
            cursor = result.cursor;
            if (result.final) return "final";
            if (result.again) return "again";
            if (typed) {
              typed = false;
              empty = 0;
              continue;
            }
            if (result.data) {
              empty = 0;
              await sleep(pollMs, true);
            } else {
              const cap = result.busy ? Math.min(maxPollMs, Math.max(idlePollMs, 300)) : maxPollMs;
              empty = empty === 0 ? idlePollMs : Math.min(cap, empty * 2);
              await sleep(empty, true);
            }
          }
          return "final";
        }

        async function main() {
          let takeover = attachOptions?.takeover === true;
          let attempt = 0;
          let ownUntil = 0;
          while (alive) {
            let outcome: "retry" | "lost" | "again" | "final";
            try {
              outcome = await session(takeover);
            } catch {
              outcome = "retry";
            }
            const held = !!connection;
            takeover = false;
            if (!alive || outcome === "final") return;
            if (outcome === "again") {
              attempt = 0;
              await sleep(waitMs);
              continue;
            }
            // The link broke: the server's lane may be fine, so let go of this view and try again.
            detach();
            // Our own link broke while we held the console: take it back from our own stale connection, for as
            // long as the server holds that. If the server lost us (another view has it), request it without force instead.
            if (held) ownUntil = outcome === "retry" ? Date.now() + heldMs : 0;
            takeover = Date.now() < ownUntil;
            attempt += 1;
            const delayMs = Math.min(maxBackoffMs, backoffMs * 2 ** (attempt - 1));
            lastKey = "";
            emit({ type: "reconnecting", attempt, delayMs });
            await sleep(delayMs);
          }
        }

        bind();
        void main();

        return {
          send(frame: TerminalInput) {
            if (frame.type === "input") {
              input.type(frame.data, frame.paste);
              nudge();
              return;
            }
            if (!alive) return;
            const next = normalizeSize(frame);
            if (!pendingSize && next.cols === sentSize.cols && next.rows === sentSize.rows) return;
            pendingSize = next;
            wake?.();
          },
          dispose() {
            if (alive) finish();
          },
        };
      },
    };
  };
}
