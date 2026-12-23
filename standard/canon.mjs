import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { validateBoundaries } from "./boundaries.mjs";
import { frozenReport } from "./frozen.mjs";
import { CanonSourceError, rulesFor } from "./canon/rules.mjs";
import { memoErrors } from "./memo.mjs";
import { contractErrors } from "./contracts.mjs";
import { ownershipErrors } from "./ownership.mjs";
import { platformNameErrors } from "./platform.mjs";
import { crossOwnerCopies } from "./quality.mjs";
import { treeErrors } from "./tree.mjs";

/** The canon checks that look at the whole tree: tree, data ownership, contracts. `ids` narrows ownership and contracts to those slices. */
export function canonErrors({ root = ".", ids = null, rules } = {}) {
  // Without a valid project.json there are no rules to check against: that is the only error to report.
  try { rulesFor(root, { rules }); } catch (error) {
    if (error instanceof CanonSourceError) return error.message.split("\n");
    throw error;
  }
  const tree = treeErrors({ root, rules });
  if (tree.length) return tree;
  return [
    ...ownershipErrors({ root, ids, rules }),
    ...contractErrors({ root, ids }),
    ...platformNameErrors({ root, rules }),
    ...frozenReport(root).errors,
    ...memoErrors({ root, rules }),
  ];
}

/** Local and archived builds use the same production-code check as the project generator. */
export function completeCanonErrors(options = {}) {
  const errors = canonErrors(options);
  if (!errors.length) errors.push(...crossOwnerCopies(options.root ?? ".", options.ids));
  return errors;
}

export function validateCanon(options = {}) {
  const errors = completeCanonErrors(options);
  if (errors.length) throw new Error(errors.join("\n"));
}

/**
 * The merged version: two branches can each be green and still break together (the same ID twice, a removed contract
 * field next to a new reader). Merges HEAD with `ref` in the object store only, unpacks the result in a temporary
 * folder and runs the canon and boundary checks there. Nothing in the working tree changes.
 */
export function validateMerged(ref, { root = "." } = {}) {
  const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  let tree;
  try {
    tree = git("merge-tree", "--write-tree", "HEAD", ref).split("\n")[0].trim();
  } catch (error) {
    throw new Error(`Слияние HEAD и ${ref} даёт конфликт: ${String(error.stdout ?? error.message).split("\n").slice(0, 6).join("; ")}`);
  }
  validateArchive(root, tree, "Объединённая версия (HEAD + " + ref + ")");
}

/** Validate only what another checkout receives. No edits to the index or worktree. */
export function validateClean({ root = ".", optional = false } = {}) {
  if (optional && !existsSync(join(root, ".git"))) return;
  const tree = execFileSync("git", ["rev-parse", "--verify", "HEAD^{tree}"], { cwd: root, encoding: "utf8" }).trim();
  validateArchive(root, tree, "Чистая копия HEAD");
}

function validateArchive(root, tree, label) {
  const scratch = mkdtempSync(join(tmpdir(), "canon-tree-"));
  const dir = join(scratch, "repo");
  try {
    mkdirSync(dir);
    const tar = join(scratch, "tree.tar");
    const archive = spawnSync("git", ["archive", "--format=tar", "--output", tar, tree], { cwd: root });
    if (archive.status !== 0) throw new Error("git archive: " + (archive.error ?? archive.stderr));
    const unpack = spawnSync("tar", ["-xf", tar, "-C", dir]);
    if (unpack.status !== 0) throw new Error("tar: " + (unpack.error ?? unpack.stderr));
    const errors = completeCanonErrors({ root: dir });
    try {
      validateBoundaries(["all"], { root: dir });
    } catch (error) {
      errors.push(...error.message.split("\n"));
    }
    if (errors.length) throw new Error(`${label} не проходит проверки:\n${errors.join("\n")}`);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}
