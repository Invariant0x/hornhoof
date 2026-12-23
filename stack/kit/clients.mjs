// Runs while building the image. Claude Code and Antigravity are closed programs and are in no layer of it: the server
// fetches each from its publisher by the same list when it is connected.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, closeSync, openSync, readFileSync, rmSync, statSync } from "node:fs";

const clients = JSON.parse(readFileSync("clients.json", "utf8"));
// One list for both architectures: the Dockerfile passes TARGETARCH.
const arch = process.argv[2];
if (arch !== "arm64" && arch !== "amd64") throw Error("Unknown architecture: " + arch);
const artifacts = [
  ["node-" + arch, "/usr/local/bin/node"],
  ["kimi", "/opt/hornhoof/kimi/main.mjs"],
  ["opencode-" + arch, "/usr/local/bin/opencode"],
  ["codex-" + arch, "/usr/local/bin/codex"],
];
function verify(path, digest) {
  if (createHash("sha256").update(readFileSync(path)).digest("hex") !== digest) {
    throw Error("Failed integrity check for " + path);
  }
}
for (const [id, dest] of artifacts) {
  const pin = clients[id];
  const archive = id + ".tar.gz";
  execFileSync("curl", ["--proto", "=https", "-fsSL", "--retry", "3", "--max-time", "240", "-o", archive, pin.url]);
  verify(archive, pin.archive_sha256);
  const file = openSync(dest + ".part", "w");
  try {
    execFileSync("tar", ["xOf", archive, pin.member], { stdio: ["ignore", file, "inherit"] });
  } finally {
    closeSync(file);
    rmSync(archive);
  }
  verify(dest + ".part", pin.sha256);
  if (statSync(dest + ".part").size !== pin.bytes) throw Error("Size mismatch for " + id);
  chmodSync(dest + ".part", 0o755);
  execFileSync("mv", [dest + ".part", dest]);
}
