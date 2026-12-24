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
  return `${layout.root}/${id}`;
}

/** The module the build registers as the slice screen (`view`), without extension. */
export function viewModule(id, root = ".", rules = null) {
  return `${directory(id, root, rules)}/${rulesFor(root, { rules: rules ?? undefined }).slice.viewModule}`;
}

/** Omitted flags follow the actual view. In a manifest-only check a referenced view is required. */
export function hasView(id, root = ".", rules = null) {
  const file = join(root, directory(id, root, rules), "feature.json");
  if (!existsSync(file)) return true;
  const { screen } = rulesFor(root, { rules: rules ?? undefined }).slice;
  if (!screen) return false;
  const flag = JSON.parse(readFileSync(file, "utf8"))[screen.flag];
  return flag ?? existsSync(join(root, directory(id, root, rules), screen.file));
}

/** Fixed depth: one name under the common scope, two under the direction scope.
 * Do not follow links or recurse into a slice to discover more slices. */
export function sliceFolders(root = ".", rules = null, errors = []) {
  const { root: base, common, directions, format, maxSegment, slug } = layoutOf(rules);
  const names = [];
  const scope = new RegExp(`^${slug}$`);
  function visit(prefix, levels) {
    const rel = prefix ? `${base}/${prefix}` : base;
    const children = readdirSync(join(root, rel), { withFileTypes: true });
    if (prefix && !children.length) errors.push(`${rel}: пустая область или направление`);
    for (const child of children) {
      const path = `${rel}/${child.name}`;
      const id = prefix ? `${prefix}/${child.name}` : child.name;
      if (child.isSymbolicLink()) {
        errors.push(`${path}: симлинк в пути среза запрещён`);
      } else if (!child.isDirectory()) {
        errors.push(`${path}: в корне области допустимы только папки, общий индекс или реестр запрещён`);
      } else if (!scope.test(child.name) || child.name.length > maxSegment) {
        errors.push(`${path}: недопустимое имя области, направления или среза`);
      } else if (!prefix) {
        if (id === common || id === directions) visit(id, id === common ? 1 : 2);
        else errors.push(`${path}: неизвестная область среза`);
      } else if (levels > 1) {
        visit(id, levels - 1);
      } else if (format.test(id)) names.push(id);
      else errors.push(`${path}: недопустимый путь среза`);
    }
  }
  if (existsSync(join(root, base))) visit("", 0);
  return names.sort((a, b) => Number(a.startsWith(directions + "/")) - Number(b.startsWith(directions + "/")) || (a < b ? -1 : a > b ? 1 : 0));
}

/** Return each declared ID once, keeping the full scope even for equal leaf names. */
export function discover(root = ".", rules = null) {
  const errors = [];
  const ids = sliceFolders(root, rules, errors);
  for (const id of ids) {
    const file = join(root, directory(id, root, rules), "feature.json");
    if (!existsSync(file) || JSON.parse(readFileSync(file, "utf8"))?.id !== id) {
      errors.push(`${file}: путь среза должен совпадать с ID ${id}`);
    }
  }
  if (errors.length) throw new Error(errors.join("\n"));
  return ids;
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
    return id === location.name ? id : null;
  } catch {
    return null;
  }
}

/** True for a path inside a slice folder. */
export function insideSlice(path) {
  return locate(path) !== null;
}
