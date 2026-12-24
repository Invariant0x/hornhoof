import type { Language } from "./ui/locale";

// A translation may take the values in another order: `{2}` there is the second value of the English sentence.
function fill(line: string, values: readonly string[]) {
  let next = 0;
  return line.replace(/\{(\d*)\}/g, (_, n: string) => values[n ? Number(n) - 1 : next++] ?? "");
}

/** The server speaks English; each sentence a person meets is its own key, `{}` standing for a value. */
export type Said = Readonly<Record<string, Readonly<Record<"ru" | "pt-BR", string>>>>;

const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// Each owner keeps its sentences; the client's assembly (`src/app/web/said.ts`) hands them all over.
const known: Record<string, Said[string]> = {};
export const learn = (words: Said) => void Object.assign(known, words);

/** `text` in `language`; a sentence with no key, an old Russian record among them, stays as it is. */
export function say(text: string, language: Language, table: Said = known): string {
  if (language === "en") return text;
  if (Object.hasOwn(table, text)) return table[text]![language];
  // A tool script's uncaught error arrives behind its JavaScript name.
  const thrown = /^(\w*Error: )([\s\S]+)$/.exec(text);
  if (thrown) return thrown[1]! + say(thrown[2]!, language, table);
  // The longest sentence first: it says the most about what `text` is.
  for (const key of Object.keys(table).filter((key) => key.includes("{}")).sort((a, b) => b.length - a.length)) {
    const found = new RegExp(`^${key.split("{}").map(escaped).join("([\\s\\S]*?)")}$`).exec(text);
    if (found) return fill(table[key]![language], found.slice(1));
  }
  return text;
}
