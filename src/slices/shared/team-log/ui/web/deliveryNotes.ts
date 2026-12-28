// What each sent file came to at its agent's CLI (F08 MEDIA): received, a voice passed as a file,
// or not delivered. The chat asks once per file, when the letter has its answer; never in a loop.

import { Listeners } from "./listeners";

export type FileDelivery = Readonly<{ cli: string; outcome: "received" | "voice_file" | "not_delivered" }>;
export type AskDelivery = (thread: string, id: string) => Promise<FileDelivery | null>;

/** Whether the letter at `index` already has an answer: a line not of yours comes after it. */
export function answered(lines: readonly { who: string }[], index: number) {
  return lines.some((line, i) => i > index && line.who !== "me");
}

export class DeliveryNotes {
  private readonly known = new Map<string, FileDelivery | null>();
  private readonly listeners = new Listeners();
  private version = 0;

  constructor(private readonly ask: AskDelivery) {}

  readonly subscribe = this.listeners.subscribe;
  readonly snapshot = () => this.version;

  /** The outcome of a sent file, once the server told it. */
  get(thread: string, id: string): FileDelivery | undefined {
    return this.known.get(thread + "/" + id) ?? undefined;
  }

  /** The letter with these files has its answer: each file is asked about once. A failed ask says nothing. */
  answered(thread: string, ids: readonly string[]) {
    for (const id of ids) {
      const key = thread + "/" + id;
      if (this.known.has(key)) continue;
      this.known.set(key, null);
      this.ask(thread, id).then(
        (delivery) => {
          if (!delivery) return;
          this.known.set(key, delivery);
          this.version += 1;
          this.listeners.notify();
        },
        () => undefined,
      );
    }
  }
}
