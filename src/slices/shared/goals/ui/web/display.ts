import schema from "../../contract/schema.json";

export type Glyph = keyof typeof schema.glyphs;
export const glyphs = Object.keys(schema.glyphs) as Glyph[];
export type Source = keyof typeof schema.sources;
export type Block = {
  id: string;
  kind: "metric" | "progress" | "list" | "group";
  source: Source;
  title: string;
  description?: string;
  caption?: string;
  fact?: string;
};
export type Board = { v: 2; label: string; glyph: Glyph; primary?: string; blocks: Block[] };

export function emptyBoard(): Board {
  return { v: 2, label: "", glyph: "overview", blocks: [] };
}

const { limits } = schema;
const blockKeys = ["id", "title", "description", "caption", "kind", "source", "fact"];
const boardKeys = ["v", "label", "glyph", "primary", "blocks"];
const identifier = (id: unknown): id is string =>
  typeof id === "string" && /^[a-z][a-z0-9_-]{0,31}$/.test(id);
function plain(value: unknown, max: number): value is string {
  if (typeof value !== "string" || !value.trim() || value.trim() !== value || [...value].length > max)
    return false;
  const lower = value.toLowerCase();
  if (/[<>\x60]/.test(value) || schema.forbidden.some((fragment) => lower.includes(fragment)))
    return false;
  for (const ch of value) {
    const n = ch.codePointAt(0)!;
    if (
      n < 32 ||
      (n >= 127 && n <= 159) ||
      (n >= 0x200b && n <= 0x200f) ||
      (n >= 0x2028 && n <= 0x202e) ||
      (n >= 0x2066 && n <= 0x2069) ||
      (n >= 0xd800 && n <= 0xdfff) ||
      n === 0xfeff ||
      n === 0x061c
    )
      return false;
  }
  return true;
}
function object(value: unknown, keys: readonly string[]): value is Record<string, unknown> {
  return (
    !!value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.getPrototypeOf(value) === Object.prototype &&
    Object.keys(value).every((k) => keys.includes(k))
  );
}
function block(v: unknown): v is Block {
  if (
    !object(v, blockKeys) ||
    !identifier(v.id) ||
    !plain(v.title, limits.title) ||
    typeof v.kind !== "string" ||
    typeof v.source !== "string" ||
    !Object.hasOwn(schema.sources, v.source) ||
    !schema.sources[v.source as Source].includes(v.kind)
  )
    return false;
  return (
    (!Object.hasOwn(v, "description") || plain(v.description, limits.description)) &&
    (!Object.hasOwn(v, "caption") || plain(v.caption, limits.caption)) &&
    (v.source === "fact" ? identifier(v.fact) : !Object.hasOwn(v, "fact"))
  );
}

function validBoard(v: unknown): v is Board {
  if (
    !object(v, boardKeys) ||
    v.v !== 2 ||
    typeof v.glyph !== "string" ||
    !Object.hasOwn(schema.glyphs, v.glyph) ||
    !Array.isArray(v.blocks) ||
    v.blocks.length > limits.blocks
  )
    return false;
  if (!v.blocks.length) return v.label === "" && v.glyph === "overview" && !Object.hasOwn(v, "primary");
  if (!plain(v.label, limits.label) || !v.blocks.every(block)) return false;
  if (new Set(v.blocks.map((b) => b.id)).size !== v.blocks.length) return false;
  return (
    !Object.hasOwn(v, "primary") ||
    v.blocks.some((b) => b.id === v.primary && (b.kind === "metric" || b.kind === "progress"))
  );
}

// Legacy presets carry no evidence of a chat approval. Keep the project and
// its tasks intact while leaving its dashboard empty until a new agreement.
export function normaliseBoard(spec: unknown): Board {
  return validBoard(spec) ? spec : emptyBoard();
}

// Treat empty optional text as absent. Only accept a kind as a shorthand
// for the primary block when exactly one block matches and no ID collides.
function normalizeProposal(board: unknown): unknown {
  if (!object(board, boardKeys) || !Array.isArray(board.blocks))
    return board;
  const blocks: unknown[] = board.blocks.map((item: unknown) => {
    if (!object(item, blockKeys)) return item;
    const copy: Record<string, unknown> = { ...item };
    if (copy.description === "") delete copy.description;
    if (copy.caption === "") delete copy.caption;
    if (copy.source !== "fact" && copy.fact === "") delete copy.fact;
    return copy;
  });
  const next: Record<string, unknown> = { ...board, blocks };
  const kind = board.primary;
  if (
    (kind === "metric" || kind === "progress") &&
    !blocks.some((b) => object(b, blockKeys) && b.id === kind)
  ) {
    const same = blocks.filter((b) => object(b, blockKeys) && b.kind === kind);
    const only = same.length === 1 ? same[0] : undefined;
    if (object(only, blockKeys) && typeof only.id === "string") next.primary = only.id;
  }
  return next;
}

export function decodeBoard(text: string): { answer: string; board: Board } {
  if (typeof text === "string" && text.length <= 16_000) {
    const raw = text.trim();
    const fenced = /^\x60{3}(?:json)?[ \t]*\r?\n([\s\S]*?)\r?\n?\x60{3}$/i.exec(raw);
    try {
      const value: unknown = JSON.parse(fenced?.[1] ?? raw);
      if (object(value, ["answer", "board"]) && plain(value.answer, limits.answer)) {
        const board = normalizeProposal(value.board);
        if (validBoard(board)) return { answer: value.answer, board };
      }
    } catch {
      /* A failed proposal never overwrites the currently accepted board. */
    }
  }
  throw new Error("Invalid board proposal");
}

export function boardInstructions(): string {
  return [
    "Answer ordinary messages in plain text. Only when proposing a dashboard or revising one at the user's request, return exactly one JSON object with keys answer and board. No markdown.",
    "answer: short message in the user's language asking for approval. Do not claim that changes were applied.",
    "board: {v:2,label:string,glyph:string,primary?:string,blocks:Block[]}. Block: {id:string,title:string,kind:string,source:string,description?:string,caption?:string,fact?:string}. Required: v, label, glyph, blocks, and in every block id, title, kind, source. No other keys.",
    "Use only relevant sources. Allowed source → kinds: " + JSON.stringify(schema.sources) + ".",
    "metric counts the source rows. tasks progress is completed / total. results are tasks with saved output. owners are assigned people and agents. Groups use actual membership. fact requires an explicitly supplied fact ID. Use its progress only when a positive target exists. Omit fact for all other sources.",
    "Optional keys description, caption, primary and fact: leave them out when not needed. Never return empty strings or placeholders for them. primary, if present, is the exact id of one metric or progress block of this board, not a kind name or a title. Use unique lowercase IDs matching [a-z][a-z0-9_-]{0,31}. Glyphs: " +
      glyphs.join(", ") +
      ".",
    "From 1 to 8 blocks. Limits: " +
      JSON.stringify(limits) +
      ". Plain single-line text. Labels describe the measure, never invent values, targets, dates, formulas or progress. No links, markup or code.",
    "Only to clear every block explicitly, return board " + JSON.stringify(emptyBoard()) + ".",
  ].join("\n");
}
