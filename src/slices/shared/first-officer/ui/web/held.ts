import { stableRequestId } from "../../../inbox/ui/web";
import { MAX_FILES, compose, split } from "../../../team-log/ui/web";
import { mayDeliverHeld, type OfficerBubble } from "./officerRules";

// The captain's answer written while no model is ready: how it waits and how it goes.

type ThreadId = { kind: string; parent?: string; selected?: { id: string } };

/** The officer's chat with a held answer at its end, once. */
export function withHeld<T extends OfficerBubble>(shown: T[], held: string | undefined): (T | OfficerBubble)[] {
  if (!held || shown.some((b) => b.who === "me" && b.body === held)) return shown;
  return [...shown, { who: "me", body: held }];
}

/**
 * Where a held answer waits across reloads: per captain and per thread (its kind, goal and subgoal), not per
 * start of the thread, so a new serial keeps it and another captain's or thread's answer is never touched.
 */
export const heldKey = (userId: string | undefined, thread: ThreadId | undefined) =>
  `officerHeld:${userId ?? "captain"}:${thread ? [thread.kind, thread.parent ?? "", thread.selected?.id ?? ""].join(":") : "-"}`;

/** A further answer joins the one already waiting, so none takes another's place. Returns what now waits. */
export function holdMore(io: { read(key: string): unknown; save(key: string, value: unknown): void }, key: string, text: string): string {
  // Only trailing file lines are files of a letter, so the files of both go to the end.
  const letters = [io.read(key), text].filter(Boolean).map((body) => split(String(body)));
  const waiting = compose(
    letters.map((l) => l.text).filter(Boolean).join("\n\n"),
    letters.flatMap((l) => l.files),
  );
  io.save(key, waiting);
  return waiting;
}

/** What of the held answer goes as one letter: a letter takes four files, the rest wait for the next one. */
export function nextLetter(held: string) {
  const { text, files } = split(held);
  return compose(text, files.slice(0, MAX_FILES));
}

/**
 * Takes a delivered answer out of what is held at this key, and returns what still waits: what was written after it was
 * sent stays. Something else held there is left as it is.
 */
export function releaseHeld(io: { read(key: string): unknown; save(key: string, value: unknown): void }, key: string, sent: string): string | undefined {
  const stored = io.read(key);
  if (typeof stored !== "string" || !stored) return undefined;
  const gone = split(sent);
  const now = split(stored);
  const ours =
    (!gone.text || now.text === gone.text || now.text.startsWith(gone.text + "\n\n")) &&
    gone.files.every((file, i) => now.files[i]?.id === file.id);
  if (!ours) return stored;
  const rest = compose(now.text.slice(gone.text.length).replace(/^\n+/, ""), now.files.slice(gone.files.length));
  io.save(key, rest || null);
  return rest || undefined;
}

/**
 * When a held answer may try to go: once per "the model became available" (and once on a start that finds it
 * available). A chance that meets a busy officer waits for it; a refused attempt waits for the next chance,
 * never for the busy flag alone.
 */
export function heldChances() {
  let available = false;
  let pending = false;
  return {
    observe(now: boolean) {
      if (now && !available) pending = true;
      available = now;
    },
    /** A letter held only because the officer was busy goes when it is free. */
    renew() {
      pending = true;
    },
    take(state: Parameters<typeof mayDeliverHeld>[0]): boolean {
      if (!pending || !mayDeliverHeld(state)) return false;
      pending = false;
      return true;
    },
  };
}

/** The request id of a held answer: the same text gives the same id, so a repeat is no second letter. */
export const heldRequestId = (officerId: string, text: string) => stableRequestId("mission", officerId, "held", text);

/**
 * Sends a held answer once: a second call for the same text while the first runs, or after it went, is ignored; after a
 * success the answer is cleared, after a failure it stays held for the next chance (same request id).
 */
export function heldDelivery(send: (text: string) => Promise<unknown>, clear: (text: string) => void) {
  let inFlight: string | undefined;
  const delivered = new Set<string>();
  return async (text: string): Promise<boolean> => {
    if (inFlight === text || delivered.has(text)) return false;
    inFlight = text;
    try {
      await send(text);
      delivered.add(text);
      clear(text);
      return true;
    } catch {
      return false;
    } finally {
      inFlight = undefined;
    }
  };
}
