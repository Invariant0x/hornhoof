import { apiCode } from "#api";

/** What the owner types: cut into requests, sent in order and never sent twice. */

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

/** What a refused request with keys means for the person: nothing where the screen already says why. */
function refusal(error: unknown): "denied" | "limit" | "lost" | undefined {
  const why = apiCode(error) ?? (error instanceof Error ? error.message : "");
  if (errorStatus(error) === 403) return "denied";
  if (why === "paused") return undefined;
  return why === "limit" ? "limit" : "lost";
}

export type InputPort = {
  /** A view is open and the server lets this viewer type. */
  allowed: () => boolean;
  send: (keys: string) => Promise<unknown>;
  /** A request reached the terminal. */
  delivered: () => void;
  refused: (why: "denied" | "limit" | "lost") => void;
};

export function createInput(port: InputPort) {
  // Pieces never cut a character; consecutive pieces are joined into one request up to `inputChunk` bytes.
  let queue: string[] = [];
  let sending = false;

  /** The next request: what waits, joined up to `inputChunk` bytes. */
  function take() {
    let keys = queue.shift()!;
    while (queue.length && encoder.encode(keys + queue[0]).length <= inputChunk) keys += queue.shift();
    return keys;
  }

  // Nothing is sent again: a request that failed or timed out is lost, never repeated.
  async function drain() {
    if (sending) return;
    sending = true;
    try {
      while (queue.length) {
        if (!port.allowed()) break;
        try {
          await port.send(take());
          port.delivered();
        } catch (error) {
          const why = refusal(error);
          if (why) port.refused(why);
          break;
        }
      }
    } finally {
      queue = [];
      sending = false;
    }
  }

  return {
    type(data: string) {
      if (!data || !port.allowed()) return;
      queue.push(...chunks(data));
      void drain();
    },
  };
}
