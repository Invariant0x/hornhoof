import type { QueueState } from "./officerRules";

export type DueLetter = QueueState["due"][number];

/**
 * Hands the captain's waiting letters over again under their own request ids, all in one pass: the inbox keeps no
 * instructions for them and blocks a letter it reaches without its sender. `sent` holds the ids this page already
 * handed to the inbox. A plan preparation cannot be handed over; it is left to the queue, which blocks it in turn.
 */
export function redeliver(
  due: readonly DueLetter[],
  sent: ReadonlySet<string>,
  senders: {
    mission(letters: DueLetter[]): Promise<unknown>;
    chat(letter: DueLetter): Promise<unknown>;
    direct(letter: DueLetter): Promise<unknown>;
  },
): Array<Promise<unknown>> {
  const fresh = due.filter((letter) => !sent.has(letter.requestId));
  const mission = fresh.filter((letter) => letter.requestId.startsWith("mission_"));
  return [
    ...(mission.length ? [senders.mission(mission)] : []),
    ...fresh.flatMap((letter) =>
      letter.requestId.startsWith("chat_") ? [senders.chat(letter)] : letter.requestId.startsWith("direct_") ? [senders.direct(letter)] : [],
    ),
  ];
}
