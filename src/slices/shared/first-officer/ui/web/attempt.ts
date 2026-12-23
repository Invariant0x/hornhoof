import { stableRequestId } from "../../../inbox/ui/web";
/** What the captain is trying to send: one attempt is one kind of letter to one addressee in one scope with one text. */
export type Attempt = {
  kind: "chat" | "mission" | "prepare" | "direct";
  recipient: string;
  /** The captain's own scope and thread (for example the held key); another captain or thread is another attempt. */
  scope: string;
  text: string;
};

/** The key a host keeps with the draft: the attempt it was made for and the turn key that names its letter. */
export type KeptAttempt = { signature: string; key: string };

/** The attempt's identity: the text counts after trim, nothing else of it is folded. */
export function attemptSignature(attempt: Attempt): string {
  return JSON.stringify([attempt.kind, attempt.recipient, attempt.scope, attempt.text.trim()]);
}

/**
 * The turn key of an attempt. The same attempt again, after a refusal or a lost answer, keeps its key, so the letter
 * has one request id and the queue holds it once. A changed text, addressee, kind or scope is a new attempt with a
 * new key. `prev` is dropped by the host with `settled` as soon as the attempt is answered; the same text sent
 * afterwards is then a new attempt too.
 */
export function attemptKey(
  prev: KeptAttempt | undefined,
  attempt: Attempt,
  makeKey: () => string,
): KeptAttempt & { reused: boolean } {
  const signature = attemptSignature(attempt);
  if (prev && prev.signature === signature) return { ...prev, reused: true };
  return { signature, key: makeKey(), reused: false };
}

/** What the host keeps once an attempt is answered or confirmed delivered: nothing. */
export const settled = (): KeptAttempt | undefined => undefined;

type Store = { read(key: string): unknown; save(key: string, value: unknown): void };

/** Where the key of a pending attempt waits with its draft: per kind and addressee, inside the captain's scope. */
export const attemptStoreKey = (scope: string, kind: Attempt["kind"], recipient: string) => `officerAttempt:${kind}:${recipient}:${scope}`;

/**
 * The turn key of this attempt. The same attempt again (after a refusal, a lost answer or a reload) gets the key it
 * had, so its letter has one request id; a changed text, addressee or kind is a new attempt. The key is kept with the
 * draft until the attempt is answered or saved in the inbox.
 */
export function attemptTurnKey(io: Store, attempt: Attempt, makeKey: () => string): string {
  const storeKey = attemptStoreKey(attempt.scope, attempt.kind, attempt.recipient);
  const stored = io.read(storeKey);
  const kept = typeof stored === "object" && stored && "signature" in stored && "key" in stored ? (stored as KeptAttempt) : undefined;
  const next = attemptKey(kept, attempt, makeKey);
  if (!next.reused) io.save(storeKey, { signature: next.signature, key: next.key });
  return next.key;
}

/** The attempt was answered or confirmed saved: its key goes, so the same text again is a new attempt. */
export function attemptAnswered(io: Store, attempt: Pick<Attempt, "scope" | "kind" | "recipient">): void {
  io.save(attemptStoreKey(attempt.scope, attempt.kind, attempt.recipient), null);
}

/** Ends the attempt whose letter this is, so the same text written again is a new letter; other attempts keep theirs. */
export function forgetAttempt(io: Store, recipientId: string, letter: { requestId: string; text: string }, scopes: readonly string[]): void {
  for (const kind of ["chat", "mission", "prepare", "direct"] as const) {
    for (const scope of scopes) {
      const stored = io.read(attemptStoreKey(scope, kind, recipientId));
      const key = typeof stored === "object" && stored && "key" in stored ? String(stored.key) : "";
      if (key && stableRequestId(kind, recipientId, key, letter.text) === letter.requestId) attemptAnswered(io, { scope, kind, recipient: recipientId });
    }
  }
}
