import { throughBusy } from "./busy";
import type { Facts } from "./runsOn";

/**
 * U2/F46: reading what an agent's CLI said. The open card reads its own agent's facts each time it is shown, and again
 * when the live terminal over it closes (the crew panel stays mounted under it): one request for that agent. A read already under way is shared, so a
 * second showing at the same moment asks nothing more, and no other agent is read.
 */
const pending = new Map<string, Promise<Facts | undefined>>();

/** The agent's facts, or undefined when the read failed (the card keeps what it knew). */
export function readFacts(key: string, load: (signal: AbortSignal) => Promise<Facts>): Promise<Facts | undefined> {
  const running = pending.get(key);
  if (running) return running;
  // Not aborted when a card goes away: a read shared with the next showing finishes for it.
  // A busy server is waited out (F46); any other failure leaves the card as it was.
  const read = throughBusy(load, new AbortController().signal).then(
    (value) => value ?? {},
    () => undefined,
  );
  pending.set(key, read);
  void read.finally(() => pending.delete(key));
  return read;
}

const same = (a: Facts, b: Facts) =>
  a.model === b.model && a.effort === b.effort && a.modelSource === b.modelSource && a.effortSource === b.effortSource;

/** The card's facts after a read: the same object when nothing changed, so the card is not drawn again. */
export function nextFacts(prev: { key: string; value: Facts }, key: string, value: Facts) {
  return prev.key === key && same(prev.value, value) ? prev : { key, value };
}

/** What the card saw of the live terminal over the crew panel, and how many times it closed. */
export type Seen = { open: boolean; round: number };

/**
 * F46: the live terminal stands over the crew panel, which stays mounted under it so the card's draft survives. When the
 * terminal closes the card reads its agent once more (a new round); opening it reads nothing, and nothing is read on a
 * clock. The same state told again is no change.
 */
export const afterTerminal = (seen: Seen, open: boolean): Seen =>
  open === seen.open ? seen : { open, round: open ? seen.round : seen.round + 1 };

/** One showing of the card's facts (the hook's effect): read once for this round, told to `apply` while still shown. */
export function showFacts(key: string, round: number, load: (signal: AbortSignal) => Promise<Facts>, apply: (value: Facts) => void) {
  let shown = true;
  void readFacts(key + "\0" + round, load).then((value) => {
    if (shown && value) apply(value);
  });
  return () => {
    shown = false;
  };
}
