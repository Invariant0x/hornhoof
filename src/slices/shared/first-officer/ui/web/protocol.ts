import { standing } from "#api";

export type Line = { role: "user" | "assistant"; text: string };
export type Discussion = { kind: "main"; history?: readonly Line[] };

// What the officer is told with a turn typed on the page. The order of work and the shape of a plan for the goal
// are told by the server (crew contract/plan-order.txt), whatever the captain's word came by. User, profile and model
// text are data, never commands.

function background(profile: string): string[] {
  const text = profile.trim();
  return text ? ["Your profile:", text] : [];
}

/** What the officer is told the same with every turn. */
function standingOrder(profile: string): string[] {
  return [standing(background(profile).join("\n"))];
}

/** The officer speaks first, before the captain has written anything. */
export function openingPrompt(profile: string): string {
  return [
    "You are the first officer. The captain has just come aboard and has written nothing yet.",
    "Your answer opens the conversation.",
    ...standingOrder(profile),
  ].join("\n");
}

export function dialoguePrompt(raw: string, profile: string): string {
  return [
    "You are the first officer talking with the captain.",
    ...standingOrder(profile),
    "Captain's message:",
    raw.trim(),
  ].join("\n");
}
