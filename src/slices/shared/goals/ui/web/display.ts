import schema from "../../contract/schema.json";

type Glyph = keyof typeof schema.glyphs;
type Source = keyof typeof schema.sources;
export type Block = {
  id: string;
  kind: "metric" | "progress" | "list" | "group";
  source: Source;
  title: string;
  description?: string;
  caption?: string;
};
export type Board = { v: 2; label: string; glyph: Glyph; primary?: string; blocks: Block[] };

export function emptyBoard(): Board {
  return { v: 2, label: "", glyph: "overview", blocks: [] };
}

const { limits } = schema;
const blockKeys = ["id", "title", "description", "caption", "kind", "source"];
const boardKeys = ["v", "label", "glyph", "primary", "blocks"];
const identifier = (id: unknown): id is string =>
  typeof id === "string" && /^[a-z][a-z0-9_-]{0,31}$/.test(id);
// Markup, control characters, lone surrogates and the invisible marks that reorder or hide text; those that join an emoji are text.
const unsafe = /[<>\x60\p{Cc}\p{Cs}\u061c\u200b\u200e\u200f\u2028-\u202e\u2066-\u2069\ufeff]/u;
function plain(value: unknown, max: number): value is string {
  if (typeof value !== "string" || !value.trim() || value.trim() !== value || [...value].length > max)
    return false;
  return !unsafe.test(value);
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
    (!Object.hasOwn(v, "caption") || plain(v.caption, limits.caption))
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
