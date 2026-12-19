// Runs only while building the offline kit. Nothing is fetched at first login.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, closeSync, openSync, readFileSync, rmSync, statSync } from "node:fs";

const clients = JSON.parse(readFileSync("clients.json", "utf8"));
const artifacts = [
  ["node-arm64", "/usr/local/bin/node", "426dc089924c1333cd68ef05f626140f6b590afffcd18d577b2c7e818aefd84a"],
  ["kimi", "/opt/hornhoof/kimi/main.mjs", "aed98f6f2c12c0bda46e7727c430b43835c585dde312e8058a12a5d2eb9a1710"],
  ["opencode-arm64", "/usr/local/bin/opencode", "a5931cbf47a2ddd72b966e2e46b7752902026f54d088736337a524ee198232e3"],
  ["antigravity-arm64", "/usr/local/bin/antigravity", "5080e164544c0fd2f94bb2734e8a510d93793f0d7f0a58e62e5b9542540d7479"],
];
function verify(path, digest) {
  if (createHash("sha256").update(readFileSync(path)).digest("hex") !== digest) {
    throw Error("Failed integrity check for " + path);
  }
}
for (const [id, dest, sha256] of artifacts) {
  const pin = clients[id];
  const archive = id + ".tar.gz";
  execFileSync("curl", ["--proto", "=https", "-fsSL", "--retry", "3", "--max-time", "240", "-o", archive, pin.url]);
  verify(archive, sha256);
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
