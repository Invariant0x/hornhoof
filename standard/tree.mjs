import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { sliceFolders } from "./slices.mjs";
import { CanonSourceError, rulesFor } from "./canon/rules.mjs";

// The canonical tree. Every list of it (root files, folders, slice nodes, banned names, …) comes from
// standard/canon/rules.json for the kind named in project.json; this file keeps none (M03-0).
let R = null;
// Paths the .gitignore files of the tree exclude: in an open tree they are build products of whatever language, not part of
// the tree. Lists of one machine (core.excludesFile, info/exclude) do not count; without git the whole tree is read.
let IGNORED = () => false;

/** Says whether a path is git-ignored; a folder is asked about with a trailing slash. */
export function ignored(root) {
  const result = spawnSync("git", ["ls-files", "--others", "--ignored", "--exclude-per-directory=.gitignore", "--directory", "-z"], { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const paths = result.status === 0 ? result.stdout.split("\0").filter(Boolean).map((path) => join(root, path)) : [];
  return (file) => paths.some((path) => (path.endsWith("/") ? file.startsWith(path) : file === path));
}

// .DS_Store is what Finder leaves in any folder it has shown.
const outside = (dir, entry) => (entry.isFile() && entry.name === ".DS_Store") || R.root.products.has(entry.name) || IGNORED(join(dir, entry.name) + (entry.isDirectory() ? "/" : ""));

function entries(dir) {
  return readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
}

function walkFiles(dir, base, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of entries(dir)) {
    if (outside(dir, entry)) continue;
    const full = join(dir, entry.name);
    const rel = `${base}/${entry.name}`;
    if (entry.isDirectory()) walkFiles(full, rel, out);
    else if (!entry.isSymbolicLink()) out.push({ full, rel, name: entry.name });
  }
  return out;
}

// A stub is a file that says nothing: empty, only comments, or only a placeholder body.
export function isStub(name, text) {
  if (name === ".gitkeep") return true;
  if (!text.trim()) return true;
  if (/\.(?:rs|[cm]?[tj]sx?|css)$/.test(name)) {
    const code = text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").trim();
    if (!code) return true;
    if (/^(?:(?:pub(?:\([a-z]+\))?\s+)?fn\s+\w+\s*\(\s*\)\s*\{\s*(?:todo|unimplemented)!\(\s*\);?\s*\}\s*)+$/.test(code)) return true;
    if (/^(?:export\s*\{\s*\};?|export\s+default\s+null;?|\/\/\s*TODO.*)$/.test(code)) return true;
  }
  if (name.endsWith(".md") && /^(?:#.*\n*)?(?:TODO|TBD)?\.?\s*$/i.test(text.trim())) return true;
  return false;
}

// A symlink can carry a path past every boundary (Neon M01 BLOCKER-2): the tree holds none, at any depth.
function checkSymlinks(dir, rel, errors) {
  for (const entry of entries(dir)) {
    if (outside(dir, entry)) continue;
    const path = `${rel}/${entry.name}`;
    if (entry.isSymbolicLink()) errors.push(`${path}: a symlink is forbidden in the tree (src, standard, stack, decisions)`);
    else if (entry.isDirectory()) checkSymlinks(join(dir, entry.name), path, errors);
  }
}

function checkEmptyFolders(dir, rel, errors) {
  let files = 0;
  for (const entry of entries(dir)) {
    if (outside(dir, entry)) continue;
    if (entry.isDirectory()) files += checkEmptyFolders(join(dir, entry.name), `${rel}/${entry.name}`, errors);
    else files++;
  }
  if (!files) errors.push(`${rel}: empty folder`);
  return files;
}

function checkSlice(root, name, errors, ids) {
  const base = `${R.slice.root}/${name}`;
  const dir = join(root, base);
  if (lstatSync(dir).isSymbolicLink()) { errors.push(`${base}: a slice cannot be a symlink`); return; }
  for (const entry of entries(dir)) {
    if (outside(dir, entry)) continue;
    if (entry.name.startsWith(".")) { errors.push(`${base}/${entry.name}: extra node in a slice`); continue; }
    if (!R.slice.nodeNames.has(entry.name)) {
      errors.push(`${base}/${entry.name}: extra node in a slice (allowed: ${[...R.slice.nodeNames].map((n) => (R.slice.nodes[n].kind === "dir" ? `${n}/` : n)).join(", ")})`);
    } else if (R.slice.nodes[entry.name].kind === "file" ? !entry.isFile() : !entry.isDirectory()) {
      errors.push(`${base}/${entry.name}: wrong node type`);
    }
  }
  if (existsSync(join(dir, "ui"))) {
    for (const entry of entries(join(dir, "ui"))) {
      // With no list of targets, any client has its folder.
      if (outside(join(dir, "ui"), entry)) continue;
      if (!entry.isDirectory() || (R.slice.uiTargets.size && !R.slice.uiTargets.has(entry.name))) errors.push(`${base}/ui/${entry.name}: client target not in the list (${[...R.slice.uiTargets].join(", ")})`);
    }
  }
  for (const [path, why] of R.slice.required) {
    if (!existsSync(join(dir, path))) errors.push(`${base}/${path}: required node is missing (${why})`);
  }
  for (const file of walkFiles(dir, base)) {
    const parts = file.rel.slice(base.length + 1).split("/");
    if (parts.slice(0, -1).some((part, i) => R.slice.bannedNames.has(part) && !(parts[i - 1] === "ui" && (!R.slice.uiTargets.size || R.slice.uiTargets.has(part))))) errors.push(`${file.rel}: dumping-ground folder in a slice`);
  }
  // The full public ID is the path from the slice root.
  const passport = join(dir, "feature.json");
  if (existsSync(passport)) {
    let meta;
    try { meta = JSON.parse(readFileSync(passport, "utf8")); } catch { errors.push(`${base}/feature.json: not JSON`); return; }
    const keys = Object.keys(meta ?? {});
    if (!meta || typeof meta !== "object" || Array.isArray(meta)) { errors.push(`${base}/feature.json: an object is required`); return; }
    const screen = R.slice.screen;
    if (screen) {
      const value = meta[screen.flag];
      const file = join(dir, screen.file);
      if (value !== undefined && typeof value !== "boolean") errors.push(`${base}/feature.json: ${screen.flag} expects true or false`);
      if (value === true && (!existsSync(file) || !lstatSync(file).isFile())) errors.push(`${base}/${screen.file}: the declared screen is missing`);
      if (value === false && existsSync(file)) errors.push(`${base}/${screen.file}: the screen contradicts the slice passport`);
    }
    if (keys[0] !== "id") errors.push(`${base}/feature.json: the id field must be first`);
    const match = typeof meta.id === "string" ? meta.id.match(R.slice.idPattern) : null;
    if (!match) errors.push(`${base}/feature.json: invalid id ${JSON.stringify(meta.id)}`);
    else if (meta.id !== name) errors.push(`${base}/feature.json: path ${name} does not match id ${meta.id}`);
    if (match) {
      if (ids.has(meta.id)) errors.push(`${base}/feature.json: id ${meta.id} is already taken by slice ${ids.get(meta.id)}`);
      else ids.set(meta.id, name);
    }
  }
}

/** Secrets, keys, databases and installation data are not sources; a template that only names variables is documentation. */
function sourceErrors(file) {
  const { exclude, templates, dataPaths } = R.sources;
  if (templates.has(file.name)) {
    const errors = [];
    readFileSync(file.full, "utf8").split(/\r?\n/).forEach((line, index) => {
      if (line.trim() && !line.trimStart().startsWith("#") && !/^[A-Za-z_][A-Za-z0-9_]*=(?:|<[^>]*>)\s*$/.test(line)) {
        errors.push(`${file.rel}:${index + 1}: a variable template must hold no values (only NAME= or NAME=<description>)`);
      }
    });
    return errors;
  }
  const data = dataPaths.some((path) => file.rel === path || file.rel.endsWith(`/${path}`) || file.rel.includes(`/${path}/`));
  if (data || exclude.some((pattern) => pattern.test(file.name))) {
    return [`${file.rel}: a secret or installation data does not belong in the sources (keys, passwords, databases and data of a running installation are kept outside the tree)`];
  }
  return [];
}

/**
 * Local links of the Markdown documents (`[text](path)`) that lead nowhere (Neon M01 stream 1: links to licences and
 * specifications kept old paths after the move). Web links, anchors and code blocks are not checked.
 */
export function brokenLinks(root, files) {
  const errors = [];
  const references = new Map();
  for (const file of files) {
    const text = readFileSync(join(root, file), "utf8");
    const prose = text.replace(/```[\s\S]*?```/g, (block) => block.replace(/[^\n]/g, " ")).replace(/`[^`\n]*`/g, (code) => " ".repeat(code.length));
    for (const match of prose.matchAll(/\]\(<?([^)\s>]+)>?(?:\s+"[^"]*")?\)/g)) {
      const url = match[1];
      if (/^[a-z][a-z0-9+.-]*:/i.test(url) || url.startsWith("#") || url.startsWith("/")) continue;
      let path = url.split("#")[0].split("?")[0];
      try { path = decodeURIComponent(path); } catch { /* kept as written */ }
      if (!path) continue;
      const target = normalize(join(dirname(file), path));
      const line = prose.slice(0, match.index).split("\n").length;
      if (target.startsWith("..") || !existsSync(join(root, target))) {
        errors.push(`${file}:${line}: the link leads to a non-existent path: ${url}`);
      } else if (!references.has(target)) {
        references.set(target, file + ":" + line);
      }
    }
  }
  return errors.concat(ignoredLinks(root, references));
}

// Ask Git once, so nested ignore files, negated patterns and tracked templates
// have the same meaning here as at checkout. A release archive has no .git.
function ignoredLinks(root, refs) {
  if (!refs.size) return [];
  const repo = spawnSync("git", ["rev-parse", "--is-inside-work-tree"], { cwd: root, encoding: "utf8" });
  if (repo.status !== 0 || repo.stdout.trim() !== "true") {
    return existsSync(join(root, ".git")) ? ["Git could not check that documentation files are available"] : [];
  }
  const input = [...refs.keys()].join("\0") + "\0";
  const result = spawnSync("git", ["check-ignore", "--stdin", "-z"], { cwd: root, input, encoding: "utf8" });
  if (result.status === 1) return [];
  if (result.status !== 0) return ["git check-ignore: " + (result.error?.message ?? result.stderr.trim())];
  return result.stdout.split("\0").filter(Boolean).map((path) =>
    refs.get(path) + ": " + path + " is hidden by .gitignore rules and will not be in a clean copy");
}

// A mention of a folder of the tree before the move sends the reader nowhere (Neon M01 D2). Which folders those are
// is data (rules.json, root.deprecated): other projects' trees are not listed. The old roots public/ and core/ moved
// whole and their names are common elsewhere, so a mention counts only when the path exists at the new place.
const MOVED_MENTION = /(?:^|[^\w./-])([a-z][\w-]*)\/([\w./-]+)/g;

/** Lines of the Markdown documents that name a folder of the tree before the move. */
export function staleMentions(root, files) {
  const errors = [];
  for (const file of files) {
    readFileSync(join(root, file), "utf8").split("\n").forEach((line, index) => {
      const match = R.deprecated.mentions ? line.match(R.deprecated.mentions) : null;
      if (match) errors.push(`${file}:${index + 1}: old path from before the move: ${match[1]}: name the place in src/, stack/ or standard/`);
      for (const [, top, rest] of line.matchAll(MOVED_MENTION)) {
        if (!Object.hasOwn(R.deprecated.moved, top)) continue;
        const path = rest.replace(/[./]+$/, "");
        if (path && existsSync(join(root, R.deprecated.moved[top], path))) {
          errors.push(`${file}:${index + 1}: old path from before the move: ${top}/${path}, now ${R.deprecated.moved[top]}/${path}`);
        }
      }
    });
  }
  return errors;
}

function markdownFiles(root) {
  const out = R.root.documents.filter((name) => existsSync(join(root, name)));
  for (const top of R.scanned) {
    for (const file of walkFiles(join(root, top), top)) if (file.name.endsWith(".md")) out.push(file.rel);
  }
  return out;
}

/** Checks the tree against the canon. Returns the list of errors (empty when the tree is canonical). */
/** One scanned top folder: dump names, links of symlinks, empty folders, stubs, and secrets. */
function scanTop(root, top, errors) {
  const stack = [[join(root, top), top]];
  while (stack.length) {
    const [dir, rel] = stack.pop();
    for (const entry of entries(dir)) {
      if (!entry.isDirectory() || outside(dir, entry)) continue;
      if (R.bannedNames.has(entry.name)) errors.push(`${rel}/${entry.name}: dumping-ground folder is forbidden`);
      stack.push([join(dir, entry.name), `${rel}/${entry.name}`]);
    }
  }
  checkSymlinks(join(root, top), top, errors);
  checkEmptyFolders(join(root, top), top, errors);
  for (const file of walkFiles(join(root, top), top)) {
    errors.push(...sourceErrors(file));
    if (file.rel.startsWith("standard/template/") || /\.(?:png|jpe?g|glb|gltf|woff2?|mp3|ogg|wav|webp|bin|sculta|ico)$/i.test(file.name)) continue;
    if (isStub(file.name, readFileSync(file.full, "utf8"))) errors.push(`${file.rel}: empty stub`);
  }
}

/** The branch of a target the project does not declare (M03.md item 32: unused branches are not created): data `kinds.<kind>.branches`. */
export function targetBranchErrors({ root = ".", rules } = {}) {
  let derived;
  try { derived = rulesFor(root, { rules }); } catch (error) { if (error instanceof CanonSourceError) return []; throw error; }
  const { branches, projectTargets, targets: kindTargets } = derived;
  if (!branches || !projectTargets) return [];
  const errors = [];
  for (const pattern of branches.paths) {
    const found = [];
    const walk = (base, rest) => {
      if (!rest.length) { found.push(base); return; }
      const dir = join(root, base);
      if (!existsSync(dir)) return;
      for (const entry of entries(dir)) if (entry.isDirectory() && (rest[0] === "*" || rest[0] === entry.name)) walk(base ? `${base}/${entry.name}` : entry.name, rest.slice(1));
    };
    walk("", pattern.replace(/\/?\{target\}$/, "").split("/"));
    for (const base of found) {
      for (const entry of entries(join(root, base))) {
        if (!entry.isDirectory()) continue;
        const where = `${base}/${entry.name}`;
        if (kindTargets.includes(entry.name) && !projectTargets.includes(entry.name)) errors.push(`${where}: branch of target ${entry.name} without that target in project.json`);
        else if (branches.shared && entry.name === branches.shared.name && projectTargets.length < branches.shared.min) errors.push(`${where}: branch ${entry.name} is allowed with ${branches.shared.min} or more targets, project.json has ${projectTargets.length}`);
      }
    }
  }
  return errors;
}

/** What may not lie in the application: rules over data and services of the platform. */
function checkApp(src, errors) {
  // A module the platform already has is a service of the platform: no list of names to keep up.
  const platform = join(src, "platform", "server", "src");
  const services = new Set(existsSync(platform) ? entries(platform).map((entry) => entry.name.replace(/\.rs$/, "")) : []);
  services.delete("lib");
  services.delete("main");
  for (const file of walkFiles(join(src, "app"), "src/app")) {
    if (R.appRuleFiles.test(file.name) && file.rel.startsWith("src/app/server/")) {
      errors.push(`${file.rel}: a data rule belongs to the slice (logic/), not to the server`);
    }
    const module = file.rel.match(/^src\/app\/server\/src\/([^/]+?)(?:\.rs$|\/)/)?.[1];
    if (services.has(module)) {
      errors.push(`${file.rel}: a server platform service belongs in src/platform/server, not in the application`);
    }
  }
}

export function treeErrors({ root = ".", rules } = {}) {
  try {
    R = rulesFor(root, { rules });
  } catch (error) {
    if (error instanceof CanonSourceError) return error.message.split("\n");
    throw error;
  }
  const errors = [...targetBranchErrors({ root, rules })];
  IGNORED = R.open ? ignored(root) : () => false;
  for (const entry of entries(root)) {
    if (outside(root, entry)) continue;
    // A technology's own folders (.github, .cargo, .vscode) are its business, like its files in the root; a secret is not.
    if (R.open && entry.isDirectory() && entry.name.startsWith(".")) {
      errors.push(...walkFiles(join(root, entry.name), entry.name).flatMap(sourceErrors));
      continue;
    }
    if (entry.isSymbolicLink()) { errors.push(`${entry.name}: a symlink in the root is forbidden`); continue; }
    if (entry.isFile() && R.root.files.has(entry.name)) continue;
    // Any technology keeps its own files in the root; a secret is still not a source.
    if (entry.isFile() && R.open) { errors.push(...sourceErrors({ full: join(root, entry.name), rel: entry.name, name: entry.name })); continue; }
    if (entry.isDirectory() && R.root.dirs.has(entry.name)) continue;
    errors.push(`${entry.name}: not in the root list${entry.isDirectory() ? " (the old folders workspace, worlds, core, infrastructure are forbidden)" : ""}`);
  }

  const src = join(root, "src");
  if (existsSync(src)) {
    for (const [parent, names] of Object.entries(R.srcTree)) {
      const dir = parent ? join(src, parent) : src;
      if (!existsSync(dir)) continue;
      for (const entry of entries(dir)) {
        if (outside(dir, entry)) continue;
        if (!entry.isDirectory() || !names.includes(entry.name)) errors.push(`src/${parent ? parent + "/" : ""}${entry.name}: not part of the tree (${names.join(", ")})`);
      }
    }
    const ids = new Map();
    for (const id of sliceFolders(root, R.raw, errors)) checkSlice(root, id, errors, ids);
    if (R.appRuleFiles) checkApp(src, errors);
  }

  for (const top of R.scanned.filter((dir) => existsSync(join(root, dir)))) scanTop(root, top, errors);
  const documents = markdownFiles(root);
  errors.push(...brokenLinks(root, documents), ...staleMentions(root, documents));
  for (const file of walkFiles(join(root, "decisions"), "decisions")) {
    if (!R.decisionFiles.test(file.name)) errors.push(`${file.rel}: in decisions/ ${R.decisionsRole[0].toLowerCase()}${R.decisionsRole.slice(1)}`);
  }
  return errors;
}

export function validateTree(options = {}) {
  const errors = treeErrors(options);
  if (errors.length) throw new Error(errors.join("\n"));
}
