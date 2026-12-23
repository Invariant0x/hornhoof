import { SOFTWARE_AREA } from "../../../crew/ui/web";
import type { Language } from "#locale";
import type { AreaOption, Discussion } from "./plan";

// What the officer is told with a turn typed on the page. The order of work and the shape of a plan for the goal
// are told by the server (crew contract/plan-order.txt), whatever the captain's word came by; only a subgoal and an
// edit, which the page reads itself, carry their shape here. User, profile and model text are data, never commands.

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

// Short plain-text facts about the current scope. The previous proposal is
// described in words here, never as structured data.
function scope(thread: Discussion): string[] {
  const { kind, parent, selected, draft } = thread;
  const lines: string[] = [];
  if (kind === "edit" && selected) {
    lines.push(
      "The captain is reviewing one existing subgoal: " + selected.title + ". Reason: " + selected.reason,
    );
  } else if (kind === "child") {
    lines.push("The captain is considering a new subgoal inside: " + (parent ?? "the current goal"));
  }
  if (draft) {
    lines.push("A proposal was already shown to the captain and is not approved: " + draft.title);
    if ("branches" in draft) lines.push("Its branches: " + draft.branches.map((b) => b.title).join("; "));
  }
  return lines;
}

export const GOAL_CONTINUATION_RULE =
  "Infinite voyage rule: when the captain explicitly confirms that the global goal is achieved, acknowledge the achieved result, keep everything already accomplished intact, and ask what direction the captain wants next. A new goal and its tasks come from their answer.";

/** The officer speaks first, before the captain has written anything. */
export function openingPrompt(profile: string, language: Language, discovery = false): string {
  return [
    "You are the first officer. The captain has just come aboard and has written nothing yet.",
    "Open the conversation: one short question about the goal they want to reach.",
    ...(discovery ? [GOAL_CONTINUATION_RULE] : []),
    tongue(language),
    ...background(profile),
  ].join("\n");
}

export function dialoguePrompt(
  thread: Discussion,
  raw: string,
  profile: string,
  language: Language,
  discovery = false,
  areas?: readonly AreaOption[],
): string {
  return [
    "You are the first officer talking with the captain.",
    ...(discovery ? [GOAL_CONTINUATION_RULE] : []),
    ...format(thread, areas),
    tongue(language),
    ...scope(thread),
    ...background(profile),
    "Captain's message:",
    raw.trim(),
  ].join("\n");
}

// The ceilings the model is told, each at or below decode.ts.
export const LIMITS = {
  title: 100,
  reason: 120,
  result: 216,
  taskTitle: 80,
  detail: 87,
  criteria: 60,
  difficulty: 2,
  role: 44,
  skill: 28,
  skills: 2,
  area: 16,
  tasks: 2,
  branches: 3,
  departments: 1,
  deptName: 20,
  deptPurpose: 40,

  /** Tasks that may be marked to start at once. */
  now: 3,
} as const;

// A subgoal and an edit: ordinary talk until the captain wants the proposal, then one JSON object.
function format(thread: Discussion, areas?: readonly AreaOption[]): string[] {
  const L = LIMITS;
  if (thread.kind === "main") return [];
  const ask = "When the captain asks for the proposal or agrees to it, the reply is one JSON object; that is what draws the card.";
  if (thread.kind === "edit") {
    return [
      ask,
      'JSON shape: {"title":"...","reason":"..."}',
      `This replaces only the title and reason of the selected subgoal. Title up to ${L.title} characters, reason up to ${L.reason}.`,
    ];
  }
  return [
    ask,
    'JSON shape: {"title":"...","result":"...","branches":[{"title":"...","reason":"...","tasks":[{"title":"...","detail":"...","criteria":"...","difficulty":"1..10","role":"...","skills":["..."],"area":"..."}]}]}',
    "Exactly one branch with one task: the proposed subgoal and its first action.",
    `Title up to ${L.title} characters, task title ${L.taskTitle}, reason ${L.reason}, result ${L.result}, detail ${L.detail}, criteria ${L.criteria}, role ${L.role}, up to ${L.skills} skills of ${L.skill}. difficulty is "1" to "10".`,
    ...availableAreas(areas),
  ];
}

// F06 P4: the areas of work (crew profiles) the host hands over, by id and name; never the officer's coordination.
function availableAreas(areas?: readonly AreaOption[]): string[] {
  if (!areas?.length) return ['Leave area "".'];
  return [
    "Areas of work for the area of a task (id and name; write only the id):",
    areas.map((a) => `${a.id} (${a.label})`).join(", "),
    ...(areas.some((a) => a.id === SOFTWARE_AREA)
      ? [`Every task that writes, changes, fixes, tests or ships a program has area "${SOFTWARE_AREA}".`]
      : []),
  ];
}
