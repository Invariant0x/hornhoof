/** F07: how the project of a repository is checked, as the owner types it (the server holds the same limits). */
export type CheckInput = { image: string; command: string[]; timeoutSec: number };

const DIGEST = /^sha256:[0-9a-f]{64}$/;
// The server refuses the same (Unicode category Cc): NUL, the other C0 characters, DEL and C1.
// oxlint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

/** The three fields of the form as a whole check, or `null` when any is not allowed. One argument per line. */
export function parseCheck(image: string, command: string, timeout: string): CheckInput | null {
  const digest = image.trim();
  if (!DIGEST.test(digest)) return null;
  const args = command
    .split("\n")
    .map((line) => line.replace(/\r$/, ""))
    .filter((line) => line !== "");
  if (args.length < 1 || args.length > 32) return null;
  for (const arg of args) {
    const length = [...arg].length;
    if (length < 1 || length > 256 || CONTROL.test(arg)) return null;
  }
  const seconds = timeout.trim();
  if (!/^\d{1,3}$/.test(seconds)) return null;
  const timeoutSec = Number(seconds);
  if (timeoutSec < 1 || timeoutSec > 900) return null;
  return { image: digest, command: args, timeoutSec };
}
