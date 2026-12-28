import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

test("Russian where agents read is refused; quoted words, screen texts and removed files pass", () => {
  const dir = mkdtempSync(join(tmpdir(), "english-"));
  const put = (name, text) => writeFileSync(join(dir, name), text);
  const git = (...args) => spawnSync("git", args, { cwd: dir });
  const run = () => spawnSync(process.execPath, [fileURLToPath(new URL("english.mjs", import.meta.url))], { cwd: dir }).status;
  git("init", "-q");
  put("AGENTS.md", "Press «Старт».\n");
  put("view.ts", '// The "Старт" button.\nexport const label = "Старт";\n');
  put("gone.yml", "name: check\n");
  git("add", ".");
  unlinkSync(join(dir, "gone.yml"));
  assert.equal(run(), 0);
  put("view.ts", "// Старт\n");
  assert.equal(run(), 1);
  put("view.ts", "");
  put("AGENTS.md", "Пиши кратко.\n");
  assert.equal(run(), 1);
});
