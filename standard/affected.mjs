import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { idOf, locate } from "./slices.mjs";

// Documents and decisions never change what a build or a test does.
const DOCUMENT = /^(?:(?:README|AGENTS|ARCHITECTURE)\.md|decisions\/.*)$/;

export function select(paths, exists = existsSync, read = readFileSync) {
  const ids = new Set();
  for (const path of paths) {
    if (DOCUMENT.test(path)) continue;
    const place = locate(path);
    if (!place) return ["all"];
    const id = idOf(place, ".", read);
    if (!id || !exists(place.dir)) return ["all"];
    ids.add(id);
  }
  return [...ids].sort();
}

export function affected(base) {
  const git = (...args) => execFileSync("git", args, { encoding: "utf8", timeout: 10000 });
  if (base?.startsWith("-")) throw new Error("Укажите ветку или SHA");
  if (!git("rev-parse", "--revs-only", "HEAD").trim()) return ["all"];
  const from = base ? git("merge-base", base, "HEAD").trim() : "HEAD";
  const tracked = git("diff", "--name-only", "--no-renames", "-z", from, "--");
  const newFiles = git("ls-files", "--others", "--exclude-standard", "-z");
  return select((tracked + newFiles).split("\0").filter(Boolean));
}
