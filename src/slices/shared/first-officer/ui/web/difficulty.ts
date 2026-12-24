export const MIN_DIFFICULTY = 1;
export const MAX_DIFFICULTY = 10;

const CANONICAL_DIFFICULTY_RE = /^(?:[1-9]|10)$/;

/** Accepts integer 1..=10 or canonical decimal string "1".."10" (for local-model grammars). */
export function parseDifficulty(value: unknown): number | undefined {
  if (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= MIN_DIFFICULTY &&
    value <= MAX_DIFFICULTY
  ) {
    return value;
  }
  if (typeof value === "string" && CANONICAL_DIFFICULTY_RE.test(value)) {
    return Number(value);
  }
  return undefined;
}

export function validDifficulty(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= MIN_DIFFICULTY &&
    value <= MAX_DIFFICULTY
  );
}
