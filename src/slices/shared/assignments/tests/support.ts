/** The first element of a list a test expects to hold one; a clear failure instead of a type assertion. */
export function first<T>(list: readonly T[], what: string): T {
  const [item] = list;
  if (item === undefined) throw new Error(`Expected ${what}, found none`);
  return item;
}

/** The element at a position a test expects to be there. */
export function at<T>(list: readonly T[], index: number, what: string): T {
  const item = list[index];
  if (item === undefined) throw new Error(`Expected ${what} at ${index}, found none`);
  return item;
}

/** A promise a test settles by hand, without a definitely-assigned `let`. */
export function deferred<T>() {
  const settle: { resolve?: (value: T) => void; reject?: (error: Error) => void } = {};
  const promise = new Promise<T>((resolve, reject) => {
    settle.resolve = resolve;
    settle.reject = reject;
  });
  return {
    promise,
    resolve: (value: T) => settle.resolve?.(value),
    reject: (error: Error) => settle.reject?.(error),
  };
}

/** SHA-256 of a text as lowercase hex, computed here on its own so a key is checked against its definition. */
export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** A short stable key as defined: the prefix and the first 32 hex of SHA-256 of the lines joined by `\n`. */
export async function shortKey(prefix: string, lines: readonly string[]): Promise<string> {
  return prefix + (await sha256Hex(lines.join("\n"))).slice(0, 32);
}

/** A request id the providers client keeps: at most 80 characters, none of them a control character. */
export function keptAsRequestId(id: string): boolean {
  return id.length <= 80 && ![...id].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127);
}
