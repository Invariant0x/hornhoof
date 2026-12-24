import { ApiError } from "#api";

/**
 * F46: a read the server refuses as busy (409 while its provider state is taken) is tried again after a short wait, a
 * few times at most; only after the last try does the failure reach the card. One timer per wait, never a repeating one,
 * and a card that went away (its signal aborted) stops waiting.
 */
export const BUSY_WAIT = 300;
export const BUSY_TRIES = 3;

/** The server's busy refusal: a 409 with the code "busy", or, from a server without codes, a 409 with none. */
export function busyRefusal(error: unknown) {
  if (!(error instanceof ApiError) || error.status !== 409) return false;
  const code = "code" in error && typeof error.code === "string" ? error.code : machineWord(error.message);
  return code === undefined || code === "busy";
}

// A refusal's text that is a machine word (owner_action_required) is its code; a sentence is none.
const machineWord = (text: string) => (/^[a-z_]+$/.test(text) ? text : undefined);

function pause(ms: number, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const stop = () => {
      clearTimeout(timer);
      reject(signal.reason);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener("abort", stop);
      resolve();
    }, ms);
    signal.addEventListener("abort", stop, { once: true });
  });
}

/** The read, tried again on busy after BUSY_WAIT, 2×BUSY_WAIT, …; any other failure, or the last one, as it is. */
export async function throughBusy<T>(load: (signal: AbortSignal) => Promise<T>, signal: AbortSignal): Promise<T> {
  for (let tried = 1; ; tried++) {
    try {
      return await load(signal);
    } catch (error) {
      if (tried >= BUSY_TRIES || signal.aborted || !busyRefusal(error)) throw error;
      await pause(BUSY_WAIT * tried, signal);
    }
  }
}
