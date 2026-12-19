import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { loadRules, rulesFor, sliceLayout } from "./canon/rules.mjs";

// Where the slices live and how their IDs look comes from standard/canon/rules.json (the same for every kind).
const layoutOf = (rules) => sliceLayout(rules ?? loadRules());

export function directory(id, _root = ".", rules = null) {
  const layout = layoutOf(rules);
  if (typeof id !== "string" || !layout.format.test(id) || id.split("/").some(s => s.length > layout.maxSegment)) {
    throw new Error(`Недопустимое имя среза: ${id}`);
  }
  return `${layout.root}/${id.slice(id.lastIndexOf("/") + 1)}`;
}

/** The module the build registers as the slice screen (`view`), without extension. */
export function viewModule(id, root = ".", rules = null) {
  return `${directory(id, root, rules)}/${rulesFor(root, { rules: rules ?? undefined }).slice.viewModule}`;
}

function folders(path) {
  if (!existsSync(path)) return [];
  return readdirSync(path, { withFileTypes: true })
    .filter(item => item.isDirectory() && !item.name.startsWith("."))
    .map(item => item.name).sort();
}

/** Public IDs of all slices: the `id` of each src/slices/<name>/feature.json. */
export function discover(root = ".", rules = null) {
  const base = layoutOf(rules).root;
  return folders(join(root, base))
    .map(name => JSON.parse(readFileSync(join(root, base, name, "feature.json"), "utf8")).id)
    .sort();
}

/** Where a repository path lives: `{ dir, name, inner }` for a path inside a slice folder, else null. */
export function locate(path, rules = null) {
  const layout = layoutOf(rules);
  const normal = String(path).replace(/\\/g, "/").replace(/^\.?\/+/, "");
  const match = normal.match(layout.pathPattern);
  return match ? { dir: `${layout.root}/${match[1]}`, canonical: true, name: match[1], inner: match[2] ?? "" } : null;
}

/** The public ID of a slice folder: the `id` of its passport. */
export function idOf(location, root = ".", read = readFileSync) {
  if (!location) return null;
  try {
    const id = JSON.parse(read(join(root, location.dir, "feature.json"), "utf8")).id;
    return typeof id === "string" ? id : null;
  } catch {
    return null;
  }
}

/** True for a path inside a slice folder. */
export function insideSlice(path) {
  return locate(path) !== null;
}
