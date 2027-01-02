// The core's programs for the image, from the release that core.json names, held to protocol 1 and to its sums:
// node stack/kit/core.mjs FOLDER arm64|amd64 ... The core's source is closed, its programs are not: core.json is the
// manifest.json of AICore's stack/releases/package.mjs, and the archives beside it lie in a release of this repository.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const releases = "https://github.com/Invariant0x/hornhoof/releases/download";
const targets = { arm64: "linux-arm64", amd64: "linux-x64" };
// A name in the archive and its place in the image's `aicore`.
const places = {
  "app-server": "app-server",
  "aicore-tool": "aicore-tool",
  "aicore-hear": "aicore-hear",
  "channel-telegram": "adapters/channel-telegram",
  "channel-slack": "adapters/channel-slack",
  "THIRD-PARTY-NOTICES.txt": "THIRD-PARTY-NOTICES.txt",
};

const die = (why) => {
  console.error(why);
  process.exit(1);
};
const sha = (path) => {
  try {
    return createHash("sha256").update(readFileSync(path)).digest("hex");
  } catch (error) {
    if (error.code === "ENOENT") return "";
    throw error;
  }
};

const [folder, ...arches] = process.argv.slice(2);
if (!folder || !arches.length || !arches.every((arch) => Object.hasOwn(targets, arch))) {
  die("Usage: node stack/kit/core.mjs FOLDER arm64|amd64 ...");
}
const manifest = JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "core.json"), "utf8"));
const { protocol, version, tag } = manifest;
if (protocol !== 1) die(`The core speaks protocol ${protocol}, the ship speaks 1.`);
if (!/^\d+\.\d+\.\d+$/.test(version) || tag !== `aicore-v${version}`) die("core.json names no release.");

for (const arch of arches) {
  const target = targets[arch];
  const asset = manifest.assets?.[target];
  if (asset?.archive !== `aicore-${version}-${target}.tar.gz`) die(`The core's release has no ${target}.`);
  const names = Object.keys(places);
  const fits = (dir, place) => names.every((name) => sha(join(dir, place(name))) === asset.files?.[name]);
  const into = join(folder, arch);
  if (fits(into, (name) => places[name])) continue;
  mkdirSync(folder, { recursive: true });
  const tmp = mkdtempSync(join(folder, ".part-"));
  try {
    const answer = await fetch(`${releases}/${tag}/${asset.archive}`);
    if (!answer.ok) throw new Error(`${tag} has no ${asset.archive}: ${answer.status}.`);
    const archive = join(tmp, asset.archive);
    writeFileSync(archive, Buffer.from(await answer.arrayBuffer()));
    if (sha(archive) !== asset.sha256) {
      throw new Error(`${asset.archive} is not the file of core.json.`);
    }
    execFileSync("tar", ["-xzf", archive, "-C", tmp, ...names]);
    if (!fits(tmp, (name) => name)) throw new Error(`A program in ${asset.archive} is not the one of core.json.`);
    for (const name of names) {
      const to = join(into, places[name]);
      mkdirSync(dirname(to), { recursive: true });
      chmodSync(join(tmp, name), name.endsWith(".txt") ? 0o644 : 0o755);
      renameSync(join(tmp, name), to);
    }
    console.log(`AICore ${version} for ${arch}: ${into}`);
  } catch (error) {
    process.exitCode = 1;
    console.error(error.message);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}
