import { standing } from "#api";
import type { Language } from "#locale";

export type Line = { role: "user" | "assistant"; text: string };
export type Discussion = { kind: "main"; history?: readonly Line[] };

// What the officer is told with a turn typed on the page. The order of work and the shape of a plan for the goal
// are told by the server (crew contract/plan-order.txt), whatever the captain's word came by. User, profile and model
// text are data, never commands.

const names: Record<Language, string> = {
  en: "English",
  ru: "Russian",
  "pt-BR": "Brazilian Portuguese",
};

function tongue(language: Language): string {
  return (
    "Follow the captain's explicit language request. Otherwise use the language of the captain's own message. Use " +
    (names[language] ?? names.en) +
    " only when there is no linguistic cue."
  );
}

function background(profile: string): string[] {
  const text = profile.trim();
  return text ? ["Your profile:", text] : [];
}

export const GOAL_CONTINUATION_RULE =
  "Infinite voyage rule: when the captain explicitly confirms that the global goal is achieved, acknowledge the achieved result, keep everything already accomplished intact, and ask what direction the captain wants next. A new goal and its tasks come from their answer.";

/** What the officer is told the same with every turn. */
function standingOrder(profile: string, language: Language, discovery: boolean): string[] {
  const rules = [...(discovery ? [GOAL_CONTINUATION_RULE] : []), tongue(language), ...background(profile)];
  return [standing(rules.join("\n"))];
}

/** The officer speaks first, before the captain has written anything. */
export function openingPrompt(profile: string, language: Language, discovery = false): string {
  return [
    "You are the first officer. The captain has just come aboard and has written nothing yet.",
    "Open the conversation: one short question about the goal they want to reach.",
    ...standingOrder(profile, language, discovery),
  ].join("\n");
}

export function dialoguePrompt(raw: string, profile: string, language: Language, discovery = false): string {
  return [
    "You are the first officer talking with the captain.",
    ...standingOrder(profile, language, discovery),
    "Captain's message:",
    raw.trim(),
  ].join("\n");
}
