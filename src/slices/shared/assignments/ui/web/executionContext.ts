import type { Member, WorkItem } from "@contract";

const MAX_SKILL_LABELS = 40;
const MAX_SKILL_CHARS = 1200;
const MAX_BRIEF_TASKS = 8;

const ADVISORY_SKILL_NOTE =
  "Advisory only: consider the task content, readiness criteria, and difficulty (1-10). If helpful, note which skills from the existing project library fit best by content and difficulty (never auto-assign from the number alone and never assume extra permissions).";

function boundedSkillLabels(source?: () => readonly { label: string }[]): string[] {
  if (!source) return [];
  const out: string[] = [];
  let total = 0;
  for (const item of source()) {
    const label = item.label.trim();
    if (!label || out.includes(label)) continue;
    if (out.length >= MAX_SKILL_LABELS || total + label.length > MAX_SKILL_CHARS) break;
    out.push(label);
    total += label.length;
  }
  return out;
}

export function chatTaskContext(
  actor: Member,
  officer: boolean,
  tasks: readonly WorkItem[],
  skillLibrary?: () => readonly { label: string }[],
): string[] {
  const own = tasks.find((w) => w.ownerIds.includes(actor.id) && w.status === "active");
  const skills = boundedSkillLabels(skillLibrary);
  const hasOwnMeta = Boolean(own && (own.difficulty !== undefined || own.acceptanceCriteria));
  const openMetaTasks = officer
    ? tasks
        .filter(
          (w) =>
            (w.status === "active" || w.status === "pending") &&
            (w.difficulty !== undefined || Boolean(w.acceptanceCriteria)),
        )
        .slice(0, MAX_BRIEF_TASKS)
    : [];
  const officerLines = openMetaTasks.length
    ? [
        "Open tasks with difficulty/criteria:",
        ...openMetaTasks.map((w) =>
          [
            `- ${w.title}`,
            w.difficulty !== undefined ? `(difficulty ${w.difficulty}/10)` : "",
            w.acceptanceCriteria ? `criteria: ${w.acceptanceCriteria}` : "",
          ]
            .filter(Boolean)
            .join(" "),
        ),
        skills.length ? `Available project skills: ${skills.join(", ")}` : "",
        ADVISORY_SKILL_NOTE,
      ]
        .filter(Boolean)
        .join("\n")
    : "";
  return [
    own ? "Task: " + own.title : "",
    own?.difficulty !== undefined ? `Difficulty: ${own.difficulty}/10` : "",
    own?.acceptanceCriteria ? "Readiness criteria: " + own.acceptanceCriteria : "",
    hasOwnMeta && skills.length > 0 ? `Available project skills: ${skills.join(", ")}` : "",
    hasOwnMeta ? ADVISORY_SKILL_NOTE : "",
    officerLines,
  ].filter(Boolean);
}
