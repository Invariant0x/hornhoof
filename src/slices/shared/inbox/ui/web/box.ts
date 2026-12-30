import { api, cleanText, randomId } from "#api";

// The box as the page knows it: it shows letters and sends one. Who gets it, when and how is the server's.

export type Letter = {
  id: string;
  from: { kind: string; id: string; name: string };
  /** Ids of members, or `group:<id>`. */
  to: readonly string[];
  text: string;
  at: number;
  read: boolean;
  via?: "app" | "telegram" | "slack";
};

export type Letters = { letters: Letter[]; more: boolean };

const BOX = "/api/shared/inbox";

/** Sends a letter; the same `id` again is the same letter. Who wrote it the server takes from the session. */
export async function send(to: readonly string[], text: string, id: string = randomId()): Promise<Letter> {
  return (await api<{ letter: Letter }>(`${BOX}/send`, { method: "POST", body: JSON.stringify({ id, to, text }) })).letter;
}

async function letters(query: Record<string, string | number | undefined>): Promise<Letters> {
  const params = new URLSearchParams(Object.entries(query).flatMap(([k, v]) => (v ? [[k, String(v)]] : [])));
  const page = await api<Letters>(`${BOX}/letters?${params}`);
  return { more: !!page.more, letters: page.letters.map((l) => ({ ...l, text: cleanText(l.text) })) };
}

/** A conversation of the person: with an agent's id or `group:<id>`, oldest first; `before`: the `at` of the first letter
 *  shown, for the page before it. */
export const talk = (of: string, before?: number) => letters({ with: of, before, limit: 20 });

/** What an agent has not read yet. */
export const unreadBox = (agentId: string, before?: number) => letters({ box: agentId, before, limit: 20 });
