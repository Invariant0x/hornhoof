// Inputs for the isolated release.sh tests. Never contact the release service.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

function writeReleaseInputs(repo, bin) {
  mkdirSync(join(repo, "stack/kit"), { recursive: true });
  mkdirSync(bin);
  for (const name of ["release.sh", "github-release.yml", "LICENSE"]) cpSync(join(import.meta.dirname, name), join(repo, "stack/kit", name));
  mkdirSync(join(repo, "decisions"));
  for (const name of ["ROADMAP.md"]) writeFileSync(join(repo, "decisions", name), name + "\n");
  writeFileSync(join(repo, "Cargo.toml"), 'version = "2.0.0"\n');
  // The source of a release pins three independent assets. Keep this entire stand offline.
  const world = { version: "aabbccddee", size: 1024, sha256: "1".repeat(64) };
  const assets = { "linux-arm64": { sha256: "2".repeat(64) }, "linux-x64": { sha256: "3".repeat(64) } };
  const core = { tag: "aicore-v0.2.11", assets };
  mkdirSync(join(repo, "src/platform/server/src"), { recursive: true });
  writeFileSync(join(repo, "src/platform/server/src/world.json"), JSON.stringify(world));
  writeFileSync(join(repo, "stack/kit/core.json"), JSON.stringify(core));
  writeFileSync(join(bin, "gh"), `#!/bin/sh
case "$1 $2" in
  "api "*/releases/tags/world-${world.version}) echo sha256:${world.sha256} ;;
  "api "*/releases/tags/${core.tag})
    echo sha256:${assets["linux-arm64"].sha256}
    if [ -z "$MISSING_X64" ]; then echo sha256:${assets["linux-x64"].sha256}; fi ;;
  *) exit 1 ;;
esac
`, { mode: 0o755 });
}

/* release.sh in a repository of its own, with docker a stub: nothing here reaches an image or the network. */
const PLATFORMS = ["macos-arm64", "macos-amd64", "linux-arm64", "linux-amd64", "windows-amd64", "windows-arm64"];
export function releaseStand() {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-release-"));
  const repo = join(dir, "repo"), bin = join(dir, "bin"), channel = join(dir, "channel"), out = join(dir, "out");
  writeReleaseInputs(repo, bin);
  const env = { ...process.env, PATH: bin + ":" + process.env.PATH, KIT_CHANNEL: channel, RELEASE_OUT: out,
    GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.com", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.com" };
  const git = (...words) => {
    const done = spawnSync("git", ["-C", repo, ...words], { encoding: "utf8", env });
    assert.equal(done.status, 0, done.stderr);
    return done.stdout.trim();
  };
  git("init", "-q");
  writeFileSync(join(repo, ".git/hornhoof-private-words"), "secret-machine\n");
  git("add", "-A");
  git("commit", "-q", "-m", "release");
  const commit = git("rev-parse", "HEAD");
  const ids = { arm64: "sha256:" + "a".repeat(64), amd64: "sha256:" + "b".repeat(64) };
  writeFileSync(join(bin, "docker"), `#!/bin/sh
for last; do :; done
arch=arm64; case "$*" in *amd64*|*${ids.amd64}*) arch=amd64 ;; esac
case "$*" in
  *app.hornhoof.commit*) echo ${commit} ;;
  *Config.Env*) echo HORNHOOF_IMAGE=1 ;;
  *.Architecture*) echo $arch ;;
  *.Id*) if [ $arch = arm64 ]; then echo ${ids.arm64}; else echo ${ids.amd64}; fi ;;
  *"--entrypoint tar"*) echo archive ;;
  *"--entrypoint find"*) printf '%s' "$CLOSED" ;;
esac
`, { mode: 0o755 });
  const kit = (platform, version = "2.0.0") => {
    const work = join(dir, "work-" + platform), top = `HornhoofTrading-${version}-${platform}`;
    rmSync(work, { recursive: true, force: true });
    mkdirSync(join(work, top), { recursive: true });
    writeFileSync(join(work, top, "manifest.json"), `{\n  "image_id": "${ids[platform.split("-")[1]]}"\n}\n`);
    const folder = join(channel, "kits", platform);
    mkdirSync(folder, { recursive: true });
    rmSync(join(folder, "hornhoof.zip"), { force: true });
    assert.equal(spawnSync("zip", ["-q", "-r", join(folder, "hornhoof.zip"), top], { cwd: work }).status, 0);
    writeFileSync(join(folder, platform.startsWith("windows") ? "hornhoof.ps1" : "hornhoof.sh"), "installer\n");
  };
  PLATFORMS.forEach((platform) => kit(platform));
  const release = (words, more = {}) => spawnSync("bash", [join(repo, "stack/kit/release.sh"), ...words],
    { encoding: "utf8", env: { ...env, ...more } });
  /* Each image on its own machine, then the kits against both. */
  const whole = () => {
    for (const image of ["image-arm64", "image-amd64"]) {
      const done = release(["image", image]);
      assert.equal(done.status, 0, done.stderr);
    }
    return release(["kits"]);
  };
  return { dir, repo, bin, channel, out, commit, git, kit, release, whole };
}
