export type Ship = { name: string };

export type Welcome =
  | { status: "new" }
  | { status: "ready"; ship: Ship };

const MIN_LENGTH = 2;
const MAX_LENGTH = 32;
const ALLOWED = /^[\p{L}\p{N} -]+$/u;
const HAS_ALNUM = /[\p{L}\p{N}]/u;

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** Название корабля: после trim 2..32 символа Unicode, буквы/цифры/пробел/дефис, минимум одна буква или цифра. */
export function validName(s: string): boolean {
  if (typeof s !== "string") return false;
  const t = s.trim();
  const len = Array.from(t).length;
  if (len < MIN_LENGTH || len > MAX_LENGTH) return false;
  return ALLOWED.test(t) && HAS_ALNUM.test(t);
}

/** Разбирает ответ API в Ship. Лишние поля игнорируются и не попадают в результат. */
export function parseShip(data: unknown): Ship {
  if (!isRecord(data)) {
    throw new Error("Некорректные данные корабля");
  }
  const name = data["name"];
  if (typeof name !== "string" || !validName(name)) {
    throw new Error("Некорректное название корабля");
  }
  return { name: name.trim() };
}

/** Разбирает ответ GET /api/workspace/welcome. */
export function parseWelcome(data: unknown): Welcome {
  if (!isRecord(data)) {
    throw new Error("Некорректный ответ приветствия");
  }
  const status = data["status"];
  if (status === "new") {
    return { status: "new" };
  }
  if (status === "ready") {
    return { status: "ready", ship: parseShip(data["ship"]) };
  }
  throw new Error("Неизвестный статус приветствия");
}

export type Profile = { name: string; email: string; ship: string };
export type ProfileProblem = "shipError" | "nameError" | "emailError" | "conflict" | "failed";

/** What the profile step answers for a trimmed form; the first problem wins, in the order of the fields. */
export function profileProblem(next: Profile): ProfileProblem | undefined {
  if (!next.name || next.name.length > 64) return "nameError";
  if (!/^[^@\s]+@[^@\s]+$/u.test(next.email)) return "emailError";
  if (!validName(next.ship)) return "shipError";
  return undefined;
}

/** A refused or failed save maps to a message; the typed values are never part of the answer. */
export function saveProblem(failure: unknown): ProfileProblem {
  const status = (failure as { status?: number } | null)?.status;
  return status === 409 ? "conflict" : status === 422 ? "emailError" : "failed";
}

/**
 * The submit of the profile step as one decision. The trimmed values come back in every case, so the
 * form keeps what was typed and the person can press the button again.
 */
export async function submitProfile(
  data: Profile,
  save: (next: Profile) => Promise<void>,
): Promise<{ next: Profile; problem?: ProfileProblem }> {
  const next = { name: data.name.trim(), email: data.email.trim(), ship: data.ship.trim() };
  const problem = profileProblem(next);
  if (problem) return { next, problem };
  try {
    await save(next);
    return { next };
  } catch (failure) {
    return { next, problem: saveProblem(failure) };
  }
}
