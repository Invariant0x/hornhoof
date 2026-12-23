/** What the owner types: cut into requests, numbered, sent in order and never sent twice. */

/** One request carries at most this many bytes of typing. */
export const inputChunk = 4096;
const encoder = new TextEncoder();

/** Typing cut into requests of at most `inputChunk` bytes, never inside a character. */
export function chunks(data: string): string[] {
  const out: string[] = [];
  let part = "";
  let size = 0;
  for (const ch of data) {
    const n = encoder.encode(ch).length;
    if (size + n > inputChunk) {
      out.push(part);
      part = "";
      size = 0;
    }
    part += ch;
    size += n;
  }
  if (part) out.push(part);
  return out;
}

export function errorStatus(error: unknown): number | undefined {
  if (typeof error !== "object" || error === null || !("status" in error)) return undefined;
  const status = (error as { status?: unknown }).status;
  return typeof status === "number" ? status : undefined;
}

/** The machine code of a refusal. Today it is the `error` of the body (the host's ApiError message); one place to change. */
function errorCode(error: unknown): string {
  return error instanceof Error ? error.message : "";
}

/** What a refused `input` means for the channel. */
export type Refusal = "denied" | "paused" | "limit" | "stale";
function refusal(error: unknown): Refusal | undefined {
  const status = errorStatus(error);
  if (status === 403) return "denied";
  if (status === 423) return "paused";
  if (status === 429 && errorCode(error) === "subscription_cap") return "limit";
  if (status === 409 && errorCode(error) === "connection_stale") return "stale";
  return undefined;
}

/** Stale, failed or unanswered: the keys are gone. A duplicate was already typed; `denied`, `paused` and `limit` have their own words. */
function keysLost(error: unknown, why: Refusal | undefined): boolean {
  return why ? why === "stale" : errorCode(error) !== "duplicate_input";
}

export type InputPort = {
  alive: () => boolean;
  /** The open connection, or nothing. */
  connection: () => string | undefined;
  /** The server lets this viewer type now. */
  allowed: () => boolean;
  send: (body: { action: "input"; connection: string; seq: number; data: string; paste?: true }) => Promise<unknown>;
  refused: (why: Refusal) => void;
  /** Typed keys did not reach the console and will not be sent again. */
  lost: () => void;
  /** A request reached the console: the screen may answer now. */
  delivered: () => void;
};

type Piece = { data: string; size: number; paste?: true };

/** The next request: typed pieces joined up to `inputChunk` bytes; a part of a paste always goes alone. */
function take(queue: Piece[]): { data: string; paste?: true } {
  const first = queue.shift()!;
  let { data, size } = first;
  while (!first.paste) {
    const next = queue[0];
    if (!next || next.paste || size + next.size > inputChunk) break;
    queue.shift();
    data += next.data;
    size += next.size;
  }
  return first.paste ? { data, paste: true } : { data };
}

export function createInput(port: InputPort) {
  // Pieces never cut a character; consecutive pieces are joined into one request up to `inputChunk` bytes.
  let queue: Piece[] = [];
  let sending = false;
  let seq = 0;
  let seqOf: string | undefined;

  // Nothing is sent again: a request that failed, timed out or went stale is lost, never repeated.
  async function drain() {
    if (sending) return;
    sending = true;
    try {
      while (port.alive() && queue.length) {
        const target = port.connection();
        if (!target || !port.allowed()) {
          port.lost();
          break;
        }
        if (seqOf !== target) {
          seqOf = target;
          seq = 0;
        }
        seq += 1;
        const next = take(queue);
        try {
          await port.send({ action: "input", connection: target, seq, ...next });
          port.delivered();
        } catch (error) {
          if (!port.alive()) break;
          const why = refusal(error);
          if (why) port.refused(why);
          if (keysLost(error, why)) port.lost();
          break;
        }
      }
    } finally {
      queue = [];
      sending = false;
    }
  }

  return {
    type(data: string, paste?: true) {
      if (!port.alive() || !data || !port.allowed()) return;
      for (const part of chunks(data))
        queue.push({ data: part, size: encoder.encode(part).length, ...(paste && { paste }) });
      void drain();
    },
    stop() {
      queue = [];
    },
  };
}
