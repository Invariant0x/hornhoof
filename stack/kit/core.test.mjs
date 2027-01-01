import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = join(dirname(fileURLToPath(import.meta.url)), "core.mjs");
const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");
const programs = ["app-server", "aicore-tool", "aicore-hear", "channel-telegram", "channel-slack", "channel-whatsapp", "THIRD-PARTY-NOTICES.txt"];

// A release of one architecture behind a stand-in `fetch`, which notes what it was asked.
function stand(t, change = (manifest) => manifest) {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-core-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const name of programs) writeFileSync(join(dir, name), `program ${name}`);
  const archive = "aicore-0.0.1-linux-arm64.tar.gz";
  execFileSync("tar", ["-czf", archive, ...programs], { cwd: dir });
  const bytes = readFileSync(join(dir, archive));
  const manifest = change({
    protocol: 1,
    version: "0.0.1",
    tag: "aicore-v0.0.1",
    assets: {
      "linux-arm64": {
        archive,
        sha256: sha(bytes),
        bytes: bytes.length,
        files: Object.fromEntries(programs.map((name) => [name, sha(`program ${name}`)])),
      },
    },
  });
  writeFileSync(join(dir, "core.json"), JSON.stringify(manifest));
  copyFileSync(script, join(dir, "core.mjs"));
  writeFileSync(join(dir, "fetch.mjs"), `import { appendFileSync, readFileSync } from "node:fs";
globalThis.fetch = async (url) => {
  appendFileSync("asked", url + "\\n");
  return new Response(readFileSync("${archive}"));
};
`);
  const out = join(dir, "out");
  return {
    out,
    asked: () => readFileSync(join(dir, "asked"), "utf8").trim().split("\n"),
    bring: () => spawnSync(process.execPath, ["--import", "./fetch.mjs", "core.mjs", out, "arm64"],
      { cwd: dir, encoding: "utf8" }),
  };
}

test("the programs of the release lie where the image takes them, and are not fetched twice", (t) => {
  const core = stand(t);
  const first = core.bring();
  assert.equal(first.status, 0, first.stderr);
  const places = ["app-server", "aicore-tool", "aicore-hear", "adapters/channel-telegram", "adapters/channel-slack"];
  for (const place of places) assert.equal(statSync(join(core.out, "arm64", place)).mode & 0o777, 0o755, place);
  assert.equal(statSync(join(core.out, "arm64/THIRD-PARTY-NOTICES.txt")).mode & 0o777, 0o644);
  assert.deepEqual(readdirSync(join(core.out, "arm64/adapters")).sort(), ["channel-slack", "channel-telegram"]);
  assert.equal(core.bring().status, 0);
  assert.deepEqual(core.asked(),
    ["https://github.com/Invariant0x/hornhoof/releases/download/aicore-v0.0.1/aicore-0.0.1-linux-arm64.tar.gz"]);
  writeFileSync(join(core.out, "arm64/aicore-tool"), "other");
  assert.equal(core.bring().status, 0);
  assert.equal(readFileSync(join(core.out, "arm64/aicore-tool"), "utf8"), "program aicore-tool");
});

test("a release of another protocol, another archive or another program is not taken", (t) => {
  const wrong = [
    (m) => ({ ...m, protocol: 2 }),
    (m) => (m.assets["linux-arm64"].sha256 = "0".repeat(64), m),
    (m) => (m.assets["linux-arm64"].files["channel-slack"] = "0".repeat(64), m),
  ];
  for (const change of wrong) {
    const core = stand(t, change);
    assert.equal(core.bring().status, 1, String(change));
    assert.equal(existsSync(join(core.out, "arm64")), false, String(change));
    if (existsSync(core.out)) assert.deepEqual(readdirSync(core.out), [], String(change));
  }
});
