import type { Letter } from "./box";

/** A chat line as the Bridge and WorkChat show it; `id` is its letter. */
export type ChatLine = { who: "mira" | "me"; body: string; id?: string; at?: number };

/** A conversation with one agent: what the agent wrote is theirs, the rest is the person's. */
export function chatLines(letters: readonly Letter[], agentId: string): ChatLine[] {
  return letters
    .filter((l) => l.text)
    .map((l) => ({ who: l.from.kind === "agent" && l.from.id === agentId ? "mira" : "me", body: l.text, id: l.id, at: l.at }));
}
