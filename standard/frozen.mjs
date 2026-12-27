import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { collectJsTsReferences, tokenizeRust } from "./boundaries.mjs";
import { discover, directory, locate } from "./slices.mjs";

const KINDS = new Set(["foreign-write", "foreign-read", "tool-path", "platform-in-app", "feature-schema"]);
const SKIP = new Set(["node_modules", "target", "dist", ".git"]);

/** The frozen list of known deviations (standard/frozen.json); it only shrinks. */
export function loadFrozen(root = ".") {
  const path = join(root, "standard/frozen.json");
  if (!existsSync(path)) return [];
  const { entries } = JSON.parse(readFileSync(path, "utf8"));
  const errors = [];
  for (const [index, entry] of entries.entries()) {
    const missing = ["kind", "owner", "file", "reason", "reviewBy"].filter((key) => !entry[key]);
    if ((entry.kind === "foreign-read" || entry.kind === "tool-path") && !entry.target) missing.push("target");
    if (missing.length) errors.push(`standard/frozen.json: entry ${index + 1}: missing fields ${missing.join(", ")}`);
    if (entry.kind && !KINDS.has(entry.kind)) errors.push(`standard/frozen.json: entry ${index + 1}: unknown kind ${entry.kind}`);
  }
  if (errors.length) throw new Error(errors.join("\n"));
  return entries;
}

const posix = (path) => path.replaceAll("\\", "/");

/** The slice folder (src/slices/<id>) a foreign-read entry points to: `target` is a slice name or a path in src/slices. */
function targetDir(entry) {
  return entry.target.startsWith("src/slices/") ? entry.target : `src/slices/${entry.target}`;
}

/**
 * True when a slice's Rust file (`file`, relative to the repository root) may read `path` (relative to the root):
 * a frozen foreign-read entry names exactly that file and the path lies in the entry's target slice.
 */
export function isFrozenRead(entries, file, path) {
  const from = posix(file);
  const to = posix(path);
  return entries.some((entry) => entry.kind === "foreign-read" && posix(entry.file) === from && (to + "/").startsWith(targetDir(entry) + "/"));
}

function filesUnder(dir, test, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIP.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) filesUnder(full, test, out);
    else if (entry.isFile() && test(entry.name)) out.push(full);
  }
  return out;
}

/**
 * The path deviations a frozen entry can describe, found in the tree itself:
 * - foreign-read: a string in a slice's Rust code that names another slice's folder (`…/slices/<other>/…`),
 *   such as a source file read at run time;
 * - tool-path: a tool in stack/ that imports (import, export from, import()) from a slice anything but its public
 *   entry (ui/web/index) or contract/.
 * `[{ kind, file, target, line }]`, `file` relative to the root, `target` the slice folder (src/slices/<id>).
 */
export function pathDeviations(root = ".") {
  const found = [];
  for (const id of discover(root)) {
    const sliceRel = directory(id, root);
    const own = id;
    for (const full of filesUnder(join(root, sliceRel), (name) => name.endsWith(".rs"))) {
      for (const token of tokenizeRust(readFileSync(full, "utf8"))) {
        if (token.type !== "string") continue;
        for (const part of token.value.split(/(?:^|\/)slices\//).slice(1)) {
          const other = locate("src/slices/" + part);
          if (other && other.name !== own) found.push({ kind: "foreign-read", file: posix(relative(root, full)), target: other.dir, text: token.value });
        }
      }
    }
  }
  const slices = resolve(root, "src/slices");
  for (const full of filesUnder(join(root, "stack"), (name) => /\.(?:[cm]?[jt]sx?)$/.test(name))) {
    for (const ref of collectJsTsReferences(full, readFileSync(full, "utf8"))) {
      // new URL(…) names a file the tool writes or reads (an art product), not code it depends on.
      if (ref.kind === "new-url" || !ref.spec.startsWith(".")) continue;
      const target = resolve(dirname(full), ref.spec.replace(/[?#].*$/, ""));
      const inside = posix(relative(slices, target));
      if (inside.startsWith("..") || !inside.includes("/")) continue;
      const place = locate("src/slices/" + inside);
      if (!place) continue;
      const { name, inner: path } = place;
      if (path === "ui/web" || /^ui\/web\/index(?:\.[cm]?[tj]sx?)?$/.test(path) || path === "contract" || path.startsWith("contract/")) continue;
      found.push({ kind: "tool-path", file: posix(relative(root, full)), target: `src/slices/${name}/${path}`, text: ref.spec });
    }
  }
  return found;
}

/**
 * The frozen deviations as lines for the report, and errors: a path deviation no entry covers, and an entry that
 * no longer matches anything (its file is gone, or the deviation it describes is) — the list only shrinks.
 */
export function frozenReport(root = ".") {
  const lines = [];
  const errors = [];
  const entries = loadFrozen(root);
  const deviations = pathDeviations(root);
  const covers = (entry, dev) => entry.kind === dev.kind && posix(entry.file) === dev.file
    && (dev.target + "/").startsWith((entry.kind === "foreign-read" ? targetDir(entry) : entry.target) + "/");
  for (const dev of deviations) {
    if (!entries.some((entry) => covers(entry, dev))) {
      errors.push(dev.kind === "foreign-read"
        ? `${dev.file}: path into another slice ${dev.target} (${dev.text}): read through contract/ or the owner's operation`
        : `${dev.file}: a tool imports slice internals ${dev.target} (${dev.text}): only ui/web/index or contract/`);
    }
  }
  for (const entry of entries) {
    const where = entry.key ? `${entry.owner} → ${entry.key}` : `${entry.owner}: ${entry.file}`;
    lines.push(`${entry.kind} · ${where} · review by ${entry.reviewBy}`);
    if (entry.kind === "foreign-read" || entry.kind === "tool-path") {
      if (!existsSync(join(root, entry.file))) errors.push(`standard/frozen.json: ${entry.file} no longer exists; remove the ${entry.kind} entry`);
      else if (!deviations.some((dev) => covers(entry, dev))) errors.push(`standard/frozen.json: entry ${entry.kind} ${entry.file} → ${entry.target} no longer matches anything; remove it`);
    }
    if (entry.kind === "feature-schema") {
      let meta = null;
      try { meta = JSON.parse(readFileSync(join(root, entry.file), "utf8")); } catch { /* reported below */ }
      if (!meta || !(entry.key in meta)) errors.push(`standard/frozen.json: ${entry.file} no longer has field ${entry.key}; remove the entry`);
    }
    if (entry.kind === "platform-in-app") {
      for (const module of entry.modules ?? []) {
        if (!existsSync(join(root, entry.file, `${module}.rs`)) && !existsSync(join(root, entry.file, module))) {
          errors.push(`standard/frozen.json: module ${module} is no longer in ${entry.file}; remove it from the entry`);
        }
      }
      if (!existsSync(join(root, entry.file))) errors.push(`standard/frozen.json: ${entry.file} no longer exists; remove the entry`);
    }
  }
  return { lines, errors };
}
