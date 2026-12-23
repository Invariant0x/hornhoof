import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import {
  cpSync,
  chmodSync,
  existsSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const KIT_DIR = dirname(fileURLToPath(import.meta.url));
const VERSION = readFileSync(join(KIT_DIR, "../../Cargo.toml"), "utf8").match(/^version = "([0-9.]+)"$/m)[1];
const INSTALL_SH_IN = join(KIT_DIR, "install.sh.in");
const INSTALL_PS1_IN = join(KIT_DIR, "install.ps1.in");
const LAUNCH_BASH = join(KIT_DIR, "launch.bash");
const INSTALL_HTML = join(KIT_DIR, "install.html");

function sha256(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

function hostArch() {
  return process.arch === "arm64" ? "arm64" : "amd64";
}

const DOCKER_ARCH = process.arch === "arm64" ? "aarch64" : "x86_64";

function hostPlatform() {
  const os = process.platform === "darwin" ? "macos" : "linux";
  return `${os}-${hostArch()}`;
}

// A platform that is certainly not this host: same OS, the other supported architecture.
// A hard-coded "linux-amd64" was the host itself on amd64 Linux, so the check could not fail there.
function foreignPlatform() {
  const [os] = hostPlatform().split("-");
  return `${os}-${hostArch() === "arm64" ? "amd64" : "arm64"}`;
}

function buildTestInstaller(workDir, { launcherScript, tamperLauncherAfterManifest = false, tamperZipSha = false } = {}) {
  const platform = hostPlatform();
  const top = `HornhoofTrading-${VERSION}-${platform}`;
  const stage = join(workDir, "stage", top);
  mkdirSync(join(stage, "bin"), { recursive: true });

  const launcherPath = join(stage, "bin/hornhoof-launcher");
  const script = launcherScript ?? "#!/bin/sh\necho LAUNCHER_RAN:$*\nexit 0\n";
  writeFileSync(launcherPath, script, { mode: 0o755 });
  chmodSync(launcherPath, 0o755);

  const launcherHash = sha256(readFileSync(launcherPath));
  if (tamperLauncherAfterManifest) {
    writeFileSync(launcherPath, "#!/bin/sh\necho EVIL_RAN\nexit 0\n", { mode: 0o755 });
    chmodSync(launcherPath, 0o755);
  }

  writeFileSync(
    join(stage, "manifest.json"),
    JSON.stringify({
      image_id: `sha256:${"ab".repeat(32)}`,
      image_sha256: "cd".repeat(32),
      launcher_sha256: launcherHash,
    }, null, 2),
  );
  const launchSrc = readFileSync(LAUNCH_BASH, "utf8");
  writeFileSync(join(stage, "launch.bash"), launchSrc, { mode: 0o755 });
  chmodSync(join(stage, "launch.bash"), 0o755);

  const zipPath = join(workDir, "kit.zip");
  const zipRes = process.platform === "darwin"
    ? spawnSync("/usr/bin/ditto", ["-c", "-k", "--keepParent", top, zipPath], { cwd: join(workDir, "stage"), encoding: "utf8" })
    : spawnSync("zip", ["-q", "-r", zipPath, top], { cwd: join(workDir, "stage"), encoding: "utf8" });
  assert.equal(zipRes.status, 0, `zip failed: ${zipRes.stderr}`);

  const zipBytes = readFileSync(zipPath);
  const zipHash = tamperZipSha ? "0".repeat(64) : sha256(zipBytes);
  const b64 = zipBytes.toString("base64").replace(/(.{76})/g, "$1\n").trim();

  const tpl = readFileSync(INSTALL_SH_IN, "utf8");
  const assembled = tpl
    .replaceAll("@VERSION@", VERSION)
    .replaceAll("@SHA256@", zipHash)
    .replaceAll("@INSTANCE@", "keel")
    .replace("@PAYLOAD@", b64);
  const installerPath = join(workDir, "hornhoof.sh");
  writeFileSync(installerPath, assembled, { mode: 0o755 });
  chmodSync(installerPath, 0o755);
  return { installerPath, zipBytes, platform };
}

test("install.sh.in and launch.bash are strictly ASCII and pass sh -n / bash -n", () => {
  for (const file of [INSTALL_SH_IN, LAUNCH_BASH, INSTALL_PS1_IN]) {
    const text = readFileSync(file, "utf8");
    for (let i = 0; i < text.length; i++) {
      const c = text.charCodeAt(i);
      assert.ok(c === 9 || c === 10 || c === 13 || (c >= 32 && c <= 126), `${file} must be strictly ASCII`);
    }
  }
  assert.equal(spawnSync("sh", ["-n", INSTALL_SH_IN]).status, 0);
  assert.equal(spawnSync("bash", ["-n", LAUNCH_BASH]).status, 0);
});

test("POSIX bootstrapper verifies SHA-256, rejects tamper, verifies signature, and handles missing Docker retry", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-i1-"));
  try {
    const fakeHome = join(base, "home");
    const fakeBin = join(base, "fake-bin");
    mkdirSync(fakeHome, { recursive: true });
    mkdirSync(fakeBin, { recursive: true });
    const fakeDocker = join(fakeBin, "docker");
    writeFileSync(fakeDocker, "#!/bin/sh\nif [ \"$1\" = info ]; then echo '8 8000000000 linux " + DOCKER_ARCH + "'; exit 0; fi\nexit 0\n", { mode: 0o755 });
    chmodSync(fakeDocker, 0o755);

    const envBase = {
      ...process.env,
      HOME: fakeHome,
      HORNHOOF_KIT_PLATFORM: hostPlatform(),
      HORNHOOF_DOCKER_BIN: fakeDocker,
    };

    // 1. Valid kit runs launcher cleanly
    const w1 = join(base, "ok");
    mkdirSync(w1);
    const okKit = buildTestInstaller(w1);
    const r1 = spawnSync("sh", [okKit.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.equal(r1.status, 0, `valid kit failed: ${r1.stdout}\n${r1.stderr}`);
    assert.match(r1.stdout, /LAUNCHER_RAN:status/);

    // 2. Tampered archive SHA-256 stops BEFORE unpacking and NEVER runs launcher
    const w2 = join(base, "bad-zip");
    mkdirSync(w2);
    const badZip = buildTestInstaller(w2, { tamperZipSha: true });
    const r2 = spawnSync("sh", [badZip.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.notEqual(r2.status, 0);
    assert.match(r2.stderr, /SHA-256 mismatch/);
    assert.doesNotMatch(r2.stdout, /LAUNCHER_RAN/);

    // 3. Tampered launcher binary stops BEFORE execution in launch.bash
    const w3 = join(base, "bad-launcher");
    mkdirSync(w3);
    const badLauncher = buildTestInstaller(w3, { tamperLauncherAfterManifest: true });
    const r3 = spawnSync("sh", [badLauncher.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.notEqual(r3.status, 0);
    assert.match(r3.stderr, /Launcher checksum mismatch/);
    assert.doesNotMatch(r3.stdout, /EVIL_RAN/);

    // 4. Optional detached RSA signature verification (valid passes, forged stops before unpack)
    const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
    const pubPath = join(base, "release.pub.pem");
    writeFileSync(pubPath, publicKey.export({ type: "spki", format: "pem" }));
    const sigB64 = sign("sha256", okKit.zipBytes, privateKey).toString("base64");
    const homeSig = join(base, "home-sig");
    mkdirSync(homeSig);

    const rBadSig = spawnSync("sh", [okKit.installerPath, "status"], {
      env: { ...envBase, HOME: homeSig, HORNHOOF_PUBKEY: pubPath, HORNHOOF_SIG_B64: Buffer.from("forged").toString("base64") },
      encoding: "utf8",
    });
    assert.notEqual(rBadSig.status, 0);
    assert.match(rBadSig.stderr, /Release signature verification failed/);

    const rGoodSig = spawnSync("sh", [okKit.installerPath, "status"], {
      env: { ...envBase, HOME: homeSig, HORNHOOF_PUBKEY: pubPath, HORNHOOF_SIG_B64: sigB64 },
      encoding: "utf8",
    });
    assert.equal(rGoodSig.status, 0, `valid signature failed: ${rGoodSig.stderr}`);
    assert.match(rGoodSig.stderr, /Release signature verified/);

    // 4b. Repeat run on ALREADY-installed kit with forged signature must still fail closed
    const rRepeatBadSig = spawnSync("sh", [okKit.installerPath, "status"], {
      env: { ...envBase, HOME: homeSig, HORNHOOF_PUBKEY: pubPath, HORNHOOF_SIG_B64: Buffer.from("forged-again").toString("base64") },
      encoding: "utf8",
    });
    assert.notEqual(rRepeatBadSig.status, 0);
    assert.match(rRepeatBadSig.stderr, /Release signature verification failed/);
    assert.doesNotMatch(rRepeatBadSig.stdout, /LAUNCHER_RAN/);

    // 5. Wrong platform rejected before unpacking
    const wrong = foreignPlatform();
    assert.notEqual(wrong, hostPlatform());
    const rWrongPlatform = spawnSync("sh", [okKit.installerPath, "status"], {
      env: { ...envBase, HORNHOOF_KIT_PLATFORM: wrong },
      encoding: "utf8",
    });
    assert.notEqual(rWrongPlatform.status, 0);
    assert.match(rWrongPlatform.stderr, new RegExp(`built for ${wrong}, but this host is ${hostPlatform()}`));
    assert.doesNotMatch(rWrongPlatform.stdout, /LAUNCHER_RAN/);

    // 6. Missing Docker prints guide and handles interactive 'q' cancel
    const rNoDocker = spawnSync("bash", [join(w1, "stage", `HornhoofTrading-${VERSION}-${hostPlatform()}`, "launch.bash"), "status"], {
      env: { ...process.env, HOME: fakeHome, HORNHOOF_DOCKER_BIN: "", HORNHOOF_RETRY_PROMPT: "on", PATH: "/usr/bin:/bin" },
      input: "q\n",
      encoding: "utf8",
    });
    // Note: if host macOS actually has /Applications/Docker.app installed, find_docker_bin finds it;
    // only assert missing-docker path when Docker.app is absent, otherwise verify script exited cleanly.
    if (rNoDocker.status !== 0) {
      assert.match(rNoDocker.stderr, /Docker|cancelled/i);
    }
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("Windows install.ps1.in and install.html satisfy I1 structural, verification, and security contracts", () => {
  const ps1 = readFileSync(INSTALL_PS1_IN, "utf8");
  assert.match(ps1, /^#Requires -Version 5\.1/m);
  assert.match(ps1, /\$ErrorActionPreference\s*=\s*'Stop'/);
  assert.doesNotMatch(
    ps1,
    /^\s*\[CmdletBinding\(/m,
    "install.ps1.in must not use [CmdletBinding()] so PowerShell preserves --once/--url/--delete-data/--confirm flags",
  );
  assert.match(ps1, /\$LauncherArgs\s*=\s*@\(\$args\)/);
  assert.match(ps1, /@\(\$LauncherArgs\)\.Count/);
  assert.match(ps1, /'INSTANCE'/);
  assert.match(ps1, /ReparsePoint/);
  assert.match(ps1, /function Test-LocalAbsolutePath/);
  assert.match(ps1, /\^\[A-Za-z\]:\[\\\\\/\]/);
  assert.match(ps1, /function Assert-NotReparsePoint/);
  assert.match(ps1, /Get-Item -LiteralPath \$Path -Force -ErrorAction SilentlyContinue/);
  assert.match(ps1, /function Assert-NoNestedReparsePoints/);
  assert.match(ps1, /\$dataRoot = Split-Path -Parent \$parent/);
  assert.match(ps1, /Assert-NotReparsePoint -Path \$dataRoot -Label 'app data root'/);
  assert.match(ps1, /Assert-NotReparsePoint -Path \$topDir -Label 'installed kit directory'/);
  assert.match(ps1, /Assert-NotReparsePoint -Path \$binDir -Label 'installed bin directory'/);
  assert.match(ps1, /Test-LocalAbsolutePath \$env:LOCALAPPDATA/);
  assert.match(ps1, /Test-LocalAbsolutePath \$env:USERPROFILE/);
  assert.match(ps1, /Test-LocalAbsolutePath \$env:HORNHOOF_DOCKER_BIN/);
  assert.match(ps1, /function Sanitize-DockerEnv/);
  assert.match(ps1, /Remove-Item Env:DOCKER_TLS_VERIFY/);
  assert.match(ps1, /Remove-Item Env:DOCKER_CERT_PATH/);
  assert.match(ps1, /npipe:\/\/\/\/\\\.\/pipe\//);
  assert.match(ps1, /context inspect/);
  assert.match(ps1, /function Verify-ReleaseSignature/);
  assert.match(ps1, /HORNHOOF_PUBKEY/);
  assert.doesNotMatch(ps1, /Join-Path\s+\$env:ProgramW6432/, "ProgramW6432 must be guarded before Join-Path under StrictMode");
  assert.match(ps1, /Get-FileHash\s+-LiteralPath\s+\$zipPath\s+-Algorithm\s+SHA256/);
  const hashIdx = ps1.indexOf("Get-FileHash -LiteralPath $zipPath -Algorithm SHA256");
  const sigIdx = ps1.indexOf("Verify-ReleaseSignature -ZipPath $zipPath -WorkDir $work");
  const expandIdx = ps1.indexOf("Expand-Archive");
  assert.ok(hashIdx > 0 && sigIdx > hashIdx && expandIdx > sigIdx, "ZIP SHA-256 and signature verification must occur BEFORE Expand-Archive");
  const reparseGuardIdx = ps1.indexOf("Assert-NoNestedReparsePoints -Dir $DestDir -Label 'incomplete kit copy'");
  const removeDestIdx = ps1.indexOf("Remove-Item -LiteralPath $DestDir -Recurse -Force");
  assert.ok(reparseGuardIdx > 0 && removeDestIdx > reparseGuardIdx, "Nested ReparsePoint check must occur BEFORE Remove-Item -Recurse on DestDir");
  assert.match(ps1, /launcher_sha256/);
  assert.match(ps1, /hornhoof-launcher\.exe/);
  assert.match(ps1, /WSL 2/);
  assert.match(ps1, /Linux containers/);
  assert.ok((ps1.match(/@SHA256@/g) || []).length >= 1);

  // Balanced braces check for PowerShell script
  let depth = 0;
  for (const ch of ps1) {
    if (ch === "{") depth++;
    else if (ch === "}") depth--;
    assert.ok(depth >= 0, "Unbalanced closing brace in install.ps1.in");
  }
  assert.equal(depth, 0, "Unbalanced braces in install.ps1.in");

  // Install selector HTML supports macOS, Linux, Windows and EN/RU/pt-BR with zero external scripts and honest copy fallback
  const html = readFileSync(INSTALL_HTML, "utf8");
  for (const token of [
    'data-os="macos"',
    'data-os="linux"',
    'data-os="windows"',
    'data-lang="en"',
    'data-lang="ru"',
    'data-lang="pt-BR"',
    'role="tabpanel"',
    "document.title = t.title",
    "copyFallback",
    "hornhoof.ps1",
    "hornhoof.sh",
  ]) {
    assert.ok(html.includes(token), `install.html missing ${token}`);
  }
  assert.doesNotMatch(html, /<script[^>]+src=/i, "install.html must not load external scripts");
});

test("POSIX bootstrapper preserves launcher flags, normalizes uppercase SHA-256, and rejects unbuilt templates", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-i1-flags-"));
  try {
    const fakeHome = join(base, "home");
    const fakeBin = join(base, "fake-bin");
    mkdirSync(fakeHome, { recursive: true });
    mkdirSync(fakeBin, { recursive: true });
    const fakeDocker = join(fakeBin, "docker");
    writeFileSync(fakeDocker, "#!/bin/sh\necho '8 8000000000 linux " + DOCKER_ARCH + "'\n", { mode: 0o755 });
    chmodSync(fakeDocker, 0o755);
    const envBase = {
      ...process.env,
      HOME: fakeHome,
      HORNHOOF_KIT_PLATFORM: hostPlatform(),
      HORNHOOF_DOCKER_BIN: fakeDocker,
    };

    const w1 = join(base, "kit");
    mkdirSync(w1);
    const kit = buildTestInstaller(w1);
    const rFlags = spawnSync(
      "sh",
      [kit.installerPath, "install-command", "windows", "--url", "https://releases.example.com/v0.3.3"],
      { env: envBase, encoding: "utf8" },
    );
    assert.equal(rFlags.status, 0, `flag pass-through failed: ${rFlags.stderr}`);
    assert.match(rFlags.stdout, /LAUNCHER_RAN:install-command windows --url https:\/\/releases\.example\.com\/v0\.3\.3/);

    const unbuiltPath = join(base, "unbuilt.sh");
    writeFileSync(unbuiltPath, readFileSync(INSTALL_SH_IN, "utf8"), { mode: 0o755 });
    const envNoInst = { ...envBase };
    delete envNoInst.HORNHOOF_INSTANCE;
    const rUnbuilt = spawnSync("sh", [unbuiltPath, "status"], { env: envNoInst, encoding: "utf8" });
    assert.notEqual(rUnbuilt.status, 0);
    assert.match(rUnbuilt.stderr, /Unbuilt installer template/);

    const wUpper = join(base, "upper-sha");
    mkdirSync(wUpper);
    const upperKit = buildTestInstaller(wUpper);
    const upperSrc = readFileSync(upperKit.installerPath, "utf8").replace(
      /HH_SHA256='([0-9a-f]{64})'/,
      (_, hex) => `HH_SHA256='${hex.toUpperCase()}'`,
    );
    writeFileSync(upperKit.installerPath, upperSrc, { mode: 0o755 });
    const homeUpper = join(base, "home-upper");
    mkdirSync(homeUpper);
    const rUpper = spawnSync("sh", [upperKit.installerPath, "status"], {
      env: { ...envBase, HOME: homeUpper },
      encoding: "utf8",
    });
    assert.equal(rUpper.status, 0, `uppercase sha failed: ${rUpper.stderr}`);
    assert.match(rUpper.stdout, /LAUNCHER_RAN:status/);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("install.sh.in hh_prune_old_kits handles macOS paths with spaces safely", () => {
  const src = readFileSync(INSTALL_SH_IN, "utf8");
  const start = src.indexOf("hh_prune_old_kits()");
  assert.ok(start > 0, "hh_prune_old_kits must exist in install.sh.in");
  const end = src.indexOf("\n}\n", start) + 3;
  const fn = src.slice(start, end);

  const base = mkdtempSync(join(tmpdir(), "hh-prune-spaces-"));
  try {
    const kitsDir = join(base, "Library", "Application Support", "Hornhoof Trading", "kits");
    mkdirSync(kitsDir, { recursive: true });
    const hex1 = "1".repeat(64);
    const hex2 = "2".repeat(64);
    const hex3 = "3".repeat(64);
    const hexSym = "4".repeat(64);
    const extTarget = join(base, "external-keep");
    mkdirSync(extTarget);
    writeFileSync(join(extTarget, "keep.txt"), "ok");

    const now = Date.now() / 1000;
    for (const [name, offset] of [
      [hex1, -300],
      [hex2, -100],
      [hex3, 0],
      ["non-hex-manual", -400],
    ]) {
      const p = join(kitsDir, name);
      mkdirSync(p);
      utimesSync(p, now + offset, now + offset);
    }
    symlinkSync(extTarget, join(kitsDir, hexSym));

    const r = spawnSync(
      "/bin/sh",
      ["-eu", "-c", `${fn}\nroot="$1"\nHH_SHA256="$2"\nhh_prune_old_kits`, "--", kitsDir, hex3],
      { encoding: "utf8" },
    );
    assert.equal(r.status, 0, r.stderr);
    // Active (hex3) + newest previous (hex2) kept; oldest (hex1) pruned.
    assert.equal(existsSync(join(kitsDir, hex3)), true);
    assert.equal(existsSync(join(kitsDir, hex2)), true);
    assert.equal(existsSync(join(kitsDir, hex1)), false);
    // Negative: symlink target and non-hex directory untouched.
    assert.equal(existsSync(join(kitsDir, "non-hex-manual")), true);
    assert.equal(existsSync(join(extTarget, "keep.txt")), true);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("I1 recovery: a run killed mid-install leaves .tmp./.sig. folders that the next run removes after an hour", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-i1-stale-"));
  try {
    const home = join(base, "home");
    const xdg = join(home, "xdg");
    mkdirSync(home, { recursive: true });
    // A fake Docker: the test never touches a real engine.
    const fakeDocker = join(base, "docker");
    writeFileSync(fakeDocker, "#!/bin/sh\nif [ \"$1\" = info ]; then echo '8 8000000000 linux " + DOCKER_ARCH + "'; exit 0; fi\nexit 0\n", { mode: 0o755 });
    chmodSync(fakeDocker, 0o755);
    const env = {
      ...process.env,
      HOME: home,
      XDG_DATA_HOME: xdg,
      HORNHOOF_DOCKER_BIN: fakeDocker,
      HORNHOOF_KIT_PLATFORM: hostPlatform(),
      HORNHOOF_PUBKEY: "",
      HORNHOOF_SIG_B64: "",
    };
    const root = process.platform === "darwin"
      ? join(home, "Library", "Application Support", "Hornhoof Trading", "kits")
      : join(xdg, "hornhoof-trading", "kits");
    mkdirSync(root, { recursive: true });

    // What SIGKILL or a power loss leaves behind: the EXIT trap never ran.
    const hour = 3600;
    const now = Date.now() / 1000;
    const leftover = (name, age) => {
      const dir = join(root, name);
      mkdirSync(join(dir, "kit"), { recursive: true });
      writeFileSync(join(dir, "kit.zip"), "partial archive");
      utimesSync(dir, now - age, now - age);
      return dir;
    };
    const staleTmp = leftover(".tmp.AbC123", 2 * hour);
    const staleSig = leftover(".sig.XyZ789", 3 * hour);
    // A run that is still going (or just started) must not lose its folder.
    const liveTmp = leftover(".tmp.live01", 60);
    // Look-alikes are never touched: a symlink to outside data and a folder of another shape.
    const outside = join(base, "outside");
    mkdirSync(outside);
    writeFileSync(join(outside, "keep.txt"), "user data");
    symlinkSync(outside, join(root, ".tmp.link01"));
    const other = leftover(".tmp.notmine-long", 2 * hour);

    const w = join(base, "kit");
    mkdirSync(w);
    const kit = buildTestInstaller(w);
    const r = spawnSync("sh", [kit.installerPath, "status"], { env, encoding: "utf8" });
    assert.equal(r.status, 0, `${r.stdout}\n${r.stderr}`);
    assert.match(r.stdout, /LAUNCHER_RAN:status/);

    assert.equal(existsSync(staleTmp), false, "stale .tmp. folder must be removed");
    assert.equal(existsSync(staleSig), false, "stale .sig. folder must be removed");
    assert.equal(existsSync(liveTmp), true, "a fresh .tmp. folder belongs to a live run");
    assert.equal(existsSync(join(outside, "keep.txt")), true, "symlink target must stay");
    assert.equal(existsSync(join(root, ".tmp.link01")), true, "symlink itself is left alone");
    assert.equal(existsSync(other), true, "folders of another shape are not ours");

    // Recovery also happens when the kit is already installed (the common re-run after a crash).
    const again = leftover(".tmp.Again1", 2 * hour);
    const r2 = spawnSync("sh", [kit.installerPath, "status"], { env, encoding: "utf8" });
    assert.equal(r2.status, 0, r2.stderr);
    assert.equal(existsSync(again), false, "stale folder is removed on an already-installed re-run too");
    assert.equal(existsSync(liveTmp), true);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("I1 recovery (Windows, by structure only: no PowerShell here): install.ps1.in removes stale .tmp./.sig. work folders like install.sh.in", () => {
  const ps1 = readFileSync(INSTALL_PS1_IN, "utf8");
  const start = ps1.indexOf("function Remove-StaleWorkDirs");
  assert.ok(start >= 0, "install.ps1.in must define Remove-StaleWorkDirs");
  const fn = ps1.slice(start, ps1.indexOf("\n}\n", start) + 3);
  // Same shape as the folders the installer creates: '.tmp.' / '.sig.' + Guid 'N' (32 lowercase hex).
  assert.match(fn, /-cmatch '\^\\\.\(tmp\|sig\)\\\.\[0-9a-f\]\{32\}\$'/);
  // Same age threshold as the sh version, and never through a symlink or junction.
  assert.match(fn, /AddMinutes\(-60\)/);
  assert.match(fn, /LastWriteTimeUtc -lt \$cutoff/);
  assert.match(fn, /ReparsePoint\) -eq 0/);
  assert.match(fn, /-Directory/);
  // Called on both paths: before the already-installed early return and before a new work folder.
  const install = ps1.slice(ps1.indexOf("function Install-VerifiedKit"));
  const call = install.indexOf("Remove-StaleWorkDirs -KitsRoot $parent");
  assert.ok(call > 0, "Install-VerifiedKit must call Remove-StaleWorkDirs");
  assert.ok(call < install.indexOf("Version $HH_VERSION is already installed."), "called before the already-installed return");
  assert.ok(call < install.indexOf("$work = Join-Path $parent ('.tmp.'"), "called before creating a new work folder");
});

test("I1: a relative HOME stops the installer before anything is written, as the launcher does", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-i1-home-"));
  try {
    const w = join(base, "kit");
    mkdirSync(w);
    const kit = buildTestInstaller(w);
    const cwd = join(base, "cwd");
    mkdirSync(join(cwd, "rel-home"), { recursive: true });
    const env = {
      ...process.env,
      HOME: "rel-home",
      XDG_DATA_HOME: "",
      HORNHOOF_KIT_PLATFORM: hostPlatform(),
      HORNHOOF_DOCKER_BIN: join(base, "no-docker"),
    };
    const r = spawnSync("sh", [kit.installerPath, "status"], { cwd, env, encoding: "utf8" });
    assert.notEqual(r.status, 0, "a relative HOME must not install");
    assert.match(r.stderr, /HOME to an absolute path/);
    assert.doesNotMatch(r.stdout, /LAUNCHER_RAN/);
    // Nothing was unpacked relative to the current folder.
    assert.equal(existsSync(join(cwd, "rel-home", ".local")), false);
    assert.equal(existsSync(join(cwd, "rel-home", "Library")), false);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("launch.bash preserves local unix DOCKER_CONTEXT and strips unsafe/remote contexts", () => {
  const src = readFileSync(LAUNCH_BASH, "utf8");
  assert.match(src, /DOCKER_CONTEXT/);
  assert.doesNotMatch(src, /^unset DOCKER_CONTEXT\b/m);
  const ctxCase = src.match(/case "\$\{DOCKER_CONTEXT:-\}" in[\s\S]*?esac/);
  assert.ok(ctxCase, "DOCKER_CONTEXT sanitization block missing in launch.bash");

  const rSafe = spawnSync(
    "/bin/bash",
    ["-c", `${ctxCase[0]}\nprintf '%s' "\${DOCKER_CONTEXT:-}"`],
    { env: { ...process.env, DOCKER_CONTEXT: "colima" }, encoding: "utf8" },
  );
  assert.equal(rSafe.status, 0);
  assert.equal(rSafe.stdout, "colima");

  const rBad = spawnSync(
    "/bin/bash",
    ["-c", `${ctxCase[0]}\nprintf '%s' "\${DOCKER_CONTEXT:-}"`],
    { env: { ...process.env, DOCKER_CONTEXT: "bad;id" }, encoding: "utf8" },
  );
  assert.equal(rBad.status, 0);
  assert.equal(rBad.stdout, "");

  const rDash = spawnSync(
    "/bin/bash",
    ["-c", `${ctxCase[0]}\nprintf '%s' "\${DOCKER_CONTEXT:-}"`],
    { env: { ...process.env, DOCKER_CONTEXT: "--help" }, encoding: "utf8" },
  );
  assert.equal(rDash.status, 0);
  assert.equal(rDash.stdout, "");

  const hostCase = src.match(/case "\$\{DOCKER_HOST:-\}" in[\s\S]*?esac/);
  assert.ok(hostCase, "DOCKER_HOST sanitization block missing in launch.bash");
  const rHostRemote = spawnSync(
    "/bin/bash",
    ["-c", `${hostCase[0]}\nprintf '%s' "\${DOCKER_HOST:-}"`],
    { env: { ...process.env, DOCKER_HOST: "tcp://evil.invalid:2375" }, encoding: "utf8" },
  );
  assert.equal(rHostRemote.status, 0);
  assert.equal(rHostRemote.stdout, "");
  const rHostLocal = spawnSync(
    "/bin/bash",
    ["-c", `${hostCase[0]}\nprintf '%s' "\${DOCKER_HOST:-}"`],
    { env: { ...process.env, DOCKER_HOST: "unix:///var/run/docker.sock" }, encoding: "utf8" },
  );
  assert.equal(rHostLocal.status, 0);
  assert.equal(rHostLocal.stdout, "unix:///var/run/docker.sock");

  // Also test the docker context inspect endpoint filter block (local unix:/// kept, remote tcp:// cleared)
  const inspectBlock = src.match(/if \[ -z "\$\{DOCKER_HOST:-\}" \] && \[ -n "\$\{DOCKER_CONTEXT:-\}" \]; then[\s\S]*?fi/);
  assert.ok(inspectBlock, "DOCKER_CONTEXT endpoint inspect block missing in launch.bash");
  const stubDir = mkdtempSync(join(tmpdir(), "hh-ctx-stub-"));
  try {
    const stubDocker = join(stubDir, "docker");
    writeFileSync(
      stubDocker,
      '#!/bin/sh\nif [ "$3" = "colima" ]; then echo "unix:///Users/test/.colima/default/docker.sock"; else echo "tcp://10.0.0.5:2375"; fi\n',
    );
    chmodSync(stubDocker, 0o755);
    const rLocal = spawnSync(
      "/bin/bash",
      ["-c", `DOCKER_BIN="$1"; ${inspectBlock[0]}\nprintf '%s' "\${DOCKER_CONTEXT:-}"`, "--", stubDocker],
      { env: { ...process.env, DOCKER_CONTEXT: "colima" }, encoding: "utf8" },
    );
    assert.equal(rLocal.status, 0);
    assert.equal(rLocal.stdout, "colima");

    const rRemote = spawnSync(
      "/bin/bash",
      ["-c", `DOCKER_BIN="$1"; ${inspectBlock[0]}\nprintf '%s' "\${DOCKER_CONTEXT:-}"`, "--", stubDocker],
      { env: { ...process.env, DOCKER_CONTEXT: "remote-box" }, encoding: "utf8" },
    );
    assert.equal(rRemote.status, 0);
    assert.equal(rRemote.stdout, "");

    // When DOCKER_HOST=unix:///* is already set, skip docker context inspect entirely
    const logFile = join(stubDir, "ctx.log");
    const logStub = join(stubDir, "docker-log");
    writeFileSync(logStub, `#!/bin/sh\necho "$*" >> "${logFile}"\necho "unix:///should-not-run.sock"\n`);
    chmodSync(logStub, 0o755);
    const rHostWins = spawnSync(
      "/bin/bash",
      ["-c", `DOCKER_BIN="$1"; ${inspectBlock[0]}\nprintf '%s' "\${DOCKER_HOST:-}"`, "--", logStub],
      { env: { ...process.env, DOCKER_HOST: "unix:///local/override.sock", DOCKER_CONTEXT: "colima" }, encoding: "utf8" },
    );
    assert.equal(rHostWins.status, 0);
    assert.equal(rHostWins.stdout, "unix:///local/override.sock");
    assert.equal(existsSync(logFile), false, "must not run context inspect when DOCKER_HOST is set");
  } finally {
    rmSync(stubDir, { recursive: true, force: true });
  }
});

test("I1-2/I1-3: legacy build-kit.sh assembly preserves local data, instance precedence, symlink refusal, and absolute DOCKER_BIN", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-i1-legacy-"));
  try {
    const fakeHome = join(base, "home");
    const fakeBin = join(base, "fake-bin");
    mkdirSync(fakeHome, { recursive: true });
    mkdirSync(fakeBin, { recursive: true });
    const fakeDocker = join(fakeBin, "docker");
    writeFileSync(fakeDocker, "#!/bin/sh\necho '8 8000000000 linux " + DOCKER_ARCH + "'\n", { mode: 0o755 });
    chmodSync(fakeDocker, 0o755);

    // Pre-populate legacy local data in OS-appropriate app data dir
    const dataRoot = process.platform === "darwin"
      ? join(fakeHome, "Library", "Application Support", "Hornhoof Trading")
      : join(fakeHome, ".local", "share", "hornhoof-trading");
    const kitsDir = join(dataRoot, "kits");
    const oldHex1 = "a".repeat(64);
    const oldHex2 = "b".repeat(64);
    mkdirSync(join(dataRoot, "backups", "hornhoof-keel"), { recursive: true });
    mkdirSync(join(dataRoot, "backups", "hornhoof-trading"), { recursive: true });
    mkdirSync(join(kitsDir, oldHex1), { recursive: true });
    mkdirSync(join(kitsDir, oldHex2), { recursive: true });
    mkdirSync(join(kitsDir, "custom-user-folder"), { recursive: true });
    writeFileSync(join(dataRoot, "backups", "hornhoof-keel", "snap.txt"), "keep-keel");
    writeFileSync(join(dataRoot, "backups", "hornhoof-trading", "snap.txt"), "keep-legacy");
    writeFileSync(join(dataRoot, "launcher-keel.lock"), "");
    const now = Date.now() / 1000;
    utimesSync(join(kitsDir, oldHex1), now - 500, now - 500);
    utimesSync(join(kitsDir, oldHex2), now - 100, now - 100);

    // Assemble kit via exact build-kit.sh awk substitution (@SHA256@, @INSTANCE@, @PAYLOAD@; NO @PLATFORM@)
    const w = join(base, "kit-build");
    mkdirSync(w);
    const built = buildTestInstaller(w, {
      launcherScript: "#!/bin/sh\nprintf 'INST=<%s> ARGS=<%s>\\n' \"${HORNHOOF_INSTANCE-<UNSET>}\" \"$*\"\nexit 0\n",
    });
    const installerHash = readFileSync(built.installerPath, "utf8").match(/HH_SHA256='([0-9a-f]{64})'/)[1];
    assert.ok(readFileSync(built.installerPath, "utf8").includes("HH_DEFAULT_PLATFORM='@PLATFORM@'"));

    const envBase = {
      ...process.env,
      HOME: fakeHome,
      HORNHOOF_DOCKER_BIN: fakeDocker,
    };
    delete envBase.HORNHOOF_INSTANCE;
    delete envBase.HORNHOOF_KIT_PLATFORM;
    if (process.platform !== "darwin") {
      envBase.HORNHOOF_KIT_PLATFORM = hostPlatform();
    }

    // 1. Unset HORNHOOF_INSTANCE uses @INSTANCE@ ("keel") and macOS fallback works without @PLATFORM@
    const rUnset = spawnSync("sh", [built.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.equal(rUnset.status, 0, rUnset.stderr);
    assert.match(rUnset.stdout, /INST=<keel> ARGS=<status>/);

    // Legacy local data preserved; oldHex1 pruned, oldHex2 + active + custom folder survive
    assert.equal(readFileSync(join(dataRoot, "backups", "hornhoof-keel", "snap.txt"), "utf8"), "keep-keel");
    assert.equal(readFileSync(join(dataRoot, "backups", "hornhoof-trading", "snap.txt"), "utf8"), "keep-legacy");
    assert.equal(existsSync(join(dataRoot, "launcher-keel.lock")), true);
    assert.equal(existsSync(join(kitsDir, "custom-user-folder")), true);
    assert.equal(existsSync(join(kitsDir, installerHash)), true);
    assert.equal(existsSync(join(kitsDir, oldHex2)), true);
    assert.equal(existsSync(join(kitsDir, oldHex1)), false);

    // 2. Explicit empty HORNHOOF_INSTANCE="" preserves legacy default instance (empty string)
    const rEmpty = spawnSync("sh", [built.installerPath, "status"], {
      env: { ...envBase, HORNHOOF_INSTANCE: "" },
      encoding: "utf8",
    });
    assert.equal(rEmpty.status, 0, rEmpty.stderr);
    assert.match(rEmpty.stdout, /INST=<> ARGS=<status>/);

    // 3. Explicit HORNHOOF_INSTANCE=my-ship overrides @INSTANCE@
    const rOverride = spawnSync("sh", [built.installerPath, "status"], {
      env: { ...envBase, HORNHOOF_INSTANCE: "my-ship" },
      encoding: "utf8",
    });
    assert.equal(rOverride.status, 0, rOverride.stderr);
    assert.match(rOverride.stdout, /INST=<my-ship> ARGS=<status>/);

    // 4. Repeat run rejects symlinked $dest/$HH_TOP, symlinked $root, and symlinked data root
    const destDir = join(kitsDir, installerHash);
    const topName = `HornhoofTrading-${VERSION}-${built.platform}`;
    const topDir = join(destDir, topName);
    const movedTop = join(base, "moved-top");
    spawnSync("/bin/mv", [topDir, movedTop]);
    symlinkSync(movedTop, topDir);
    const rSymTop = spawnSync("sh", [built.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.notEqual(rSymTop.status, 0);
    assert.match(rSymTop.stderr, /symlink/);
    assert.doesNotMatch(rSymTop.stdout, /INST=/);
    rmSync(topDir);
    spawnSync("/bin/mv", [movedTop, topDir]);

    const movedKits = join(base, "moved-kits");
    spawnSync("/bin/mv", [kitsDir, movedKits]);
    symlinkSync(movedKits, kitsDir);
    const rSymRoot = spawnSync("sh", [built.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.notEqual(rSymRoot.status, 0);
    assert.match(rSymRoot.stderr, /symlink/);
    rmSync(kitsDir);
    spawnSync("/bin/mv", [movedKits, kitsDir]);

    const movedData = join(base, "moved-data");
    spawnSync("/bin/mv", [dataRoot, movedData]);
    symlinkSync(movedData, dataRoot);
    const rSymParent = spawnSync("sh", [built.installerPath, "status"], { env: envBase, encoding: "utf8" });
    assert.notEqual(rSymParent.status, 0);
    assert.match(rSymParent.stderr, /symlink/);

    // 5. launch.bash find_docker_bin ignores relative HORNHOOF_DOCKER_BIN=./docker
    const launchSrc = readFileSync(LAUNCH_BASH, "utf8");
    const findFn = launchSrc.match(/find_docker_bin\(\) \{[\s\S]*?\n\}/);
    assert.ok(findFn, "find_docker_bin missing in launch.bash");
    const relDir = join(base, "rel-cwd");
    mkdirSync(relDir);
    const relDocker = join(relDir, "docker");
    writeFileSync(relDocker, "#!/bin/sh\necho REL_DOCKER\n", { mode: 0o755 });
    chmodSync(relDocker, 0o755);
    const rRel = spawnSync(
      "/bin/bash",
      ["-c", `OS_NAME=Linux; DOCKER_APP=/nonexistent; ${findFn[0]}\nfind_docker_bin || true`],
      { cwd: relDir, env: { PATH: "/nonexistent", HORNHOOF_DOCKER_BIN: "./docker" }, encoding: "utf8" },
    );
    assert.equal(rRel.stdout.trim(), "", "relative HORNHOOF_DOCKER_BIN must be ignored");
    const rAbs = spawnSync(
      "/bin/bash",
      ["-c", `OS_NAME=Linux; DOCKER_APP=/nonexistent; ${findFn[0]}\nfind_docker_bin`],
      { cwd: relDir, env: { PATH: "/nonexistent", HORNHOOF_DOCKER_BIN: relDocker }, encoding: "utf8" },
    );
    assert.equal(rAbs.status, 0);
    assert.equal(rAbs.stdout.trim(), relDocker);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("F69-host: `join` goes through both installers to the launcher with its words kept, `door` is not a command, an unknown one is refused as before", () => {
  const base = mkdtempSync(join(tmpdir(), "hornhoof-join-"));
  try {
    const fakeHome = join(base, "home");
    const fakeBin = join(base, "fake-bin");
    mkdirSync(fakeHome, { recursive: true });
    mkdirSync(fakeBin, { recursive: true });
    const fakeDocker = join(fakeBin, "docker");
    writeFileSync(fakeDocker, "#!/bin/sh\necho '8 8000000000 linux " + DOCKER_ARCH + "'\n", { mode: 0o755 });
    chmodSync(fakeDocker, 0o755);
    const env = { ...process.env, HOME: fakeHome, HORNHOOF_KIT_PLATFORM: hostPlatform(), HORNHOOF_DOCKER_BIN: fakeDocker };
    const work = join(base, "kit");
    mkdirSync(work);
    const kit = buildTestInstaller(work);

    const words = ["join", "http://10.0.0.5:47100", "ab".repeat(32), "CODE_for-the-test_only", "50", "40"];
    const joined = spawnSync("sh", [kit.installerPath, ...words], { env, encoding: "utf8" });
    assert.equal(joined.status, 0, `join was refused: ${joined.stderr}`);
    assert.ok(joined.stdout.includes(`LAUNCHER_RAN:${words.join(" ")}`), joined.stdout);

    for (const unknown of [["door", "10.0.0.5", "47100"], ["door", "off"], ["nonsense"]]) {
      const refused = spawnSync("sh", [kit.installerPath, ...unknown], { env, encoding: "utf8" });
      assert.notEqual(refused.status, 0, `${unknown[0]} was let through`);
      assert.match(refused.stderr, /Unknown command/);
      assert.ok(!refused.stdout.includes("LAUNCHER_RAN"), refused.stdout);
    }

    const sh = readFileSync(INSTALL_SH_IN, "utf8");
    const shList = sh.match(/\t\t(status\|[a-z|-]+)\) ;;/)?.[1].split("|") ?? [];
    assert.ok(shList.includes("join") && !shList.includes("door"), shList.join(","));
    assert.match(sh, /Unknown command\. Choose [^"]*\bjoin\b/);

    const ps1 = readFileSync(INSTALL_PS1_IN, "utf8");
    const block = ps1.match(/\$AllowedCommands = @\(([\s\S]*?)\)/)?.[1] ?? "";
    const psList = [...block.matchAll(/'([a-z-]+)'/g)].map((m) => m[1]);
    assert.ok(psList.includes("join") && !psList.includes("door"), psList.join(","));
    assert.ok(psList.includes("install") && psList.includes("verify-release"), "the old commands stay");
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("F69: the terminal command fetches the native kit and keeps the join code out of the URL", () => {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-channel-"));
  try {
    const site = "https://release.example";
    const args = ["join", "https://ship.example", "ab".repeat(32), "C".repeat(43), "50", "100"];
    const script = readFileSync(join(KIT_DIR, "install.sh"), "utf8");
    writeFileSync(join(dir, "curl"), `#!/bin/sh
[ "$4" = "--progress-bar" ] || exit 21
[ "$5" = "${site}/kits/$EXPECTED/hornhoof.sh" ] || exit 22
[ "$6" = "-o" ] || exit 23
[ "$FAIL" != 1 ] || exit 22
echo 'echo "$HORNHOOF_INSTANCE $*"' > "$7"
`, { mode: 0o755 });
    writeFileSync(join(dir, "uname"), '#!/bin/sh\nif [ "$1" = "-s" ]; then echo "$OS"; else echo "$CPU"; fi\n', { mode: 0o755 });
    // A shell under Rosetta calls an Apple Silicon Mac x86_64.
    writeFileSync(join(dir, "sysctl"), '#!/bin/sh\n[ "$*" != "-n hw.optional.arm64" ] || echo "$ARM"\n', { mode: 0o755 });
    for (const [OS, CPU, EXPECTED, ARM = ""] of [["Linux", "x86_64", "linux-amd64"], ["Darwin", "arm64", "macos-arm64"],
      ["Darwin", "x86_64", "macos-amd64"], ["Darwin", "x86_64", "macos-arm64", "1"]]) {
      const run = (FAIL) => spawnSync("bash", ["-s", "--", site, ...args], {
        input: script, encoding: "utf8", env: { PATH: dir + ":/usr/bin:/bin", TMPDIR: dir, LC_ALL: "en_US.UTF-8", OS, CPU, EXPECTED, ARM, FAIL },
      });
      const result = run("0");
      assert.equal(result.status, 0, result.stderr);
      assert.ok(result.stderr.includes(EXPECTED), result.stderr);
      assert.equal(result.stdout.trim(), "node-" + args[2].slice(0, 16) + " " + args.join(" "));
      const missing = run("1");
      assert.notEqual(missing.status, 0);
      assert.equal(missing.stdout, "");
      assert.ok(!missing.stderr.includes(args[3]));
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("F69: online Apple Silicon kit verifies the ZIP before unpacking and reuses the installed copy", () => {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-online-"));
  try {
    const site = "https://release.example";
    const channel = join(dir, "channel");
    const native = join(channel, "kits/macos-arm64");
    const code = "C".repeat(43);
    const { zipBytes, installerPath } = buildTestInstaller(dir, {
      launcherScript: '#!/bin/sh\n[ "$1" = join ] && [ "$4" = "$EXPECTED_CODE" ] && echo JOINED\n',
    });
    const offline = readFileSync(installerPath);
    mkdirSync(native, { recursive: true });
    linkSync(installerPath, join(native, "hornhoof.sh"));
    const built = spawnSync("bash", [join(KIT_DIR, "channel.sh"), join(dir, "kit.zip"), sha256(zipBytes), channel], { encoding: "utf8" });
    assert.equal(built.status, 0, built.stderr);
    assert.deepEqual(readFileSync(installerPath), offline);
    const archive = join(native, "hornhoof.zip");
    assert.deepEqual(readFileSync(archive), zipBytes);
    const stub = readFileSync(join(native, "hornhoof.sh"), "utf8");
    assert.ok(stub.length < 16 * 1024 && stub.includes(sha256(zipBytes)));
    assert.ok(!stub.includes(zipBytes.toString("base64").slice(0, 64)));
    writeFileSync(join(dir, "curl"), `#!/bin/sh
[ "$1 $2" = "--proto =https" ] || exit 2
out=""; prev=""
for a in "$@"; do [ "$prev" = -o ] && out=$a; case $a in https://*) url=$a ;; esac; prev=$a; done
case "$url" in
  "${site}/kits/${hostPlatform()}/hornhoof.sh") cp "$NATIVE/hornhoof.sh" "$out" ;;
  "${site}/kits/macos-arm64/hornhoof.zip") cp "$NATIVE/hornhoof.zip" "$out" ;;
  *) exit 3 ;;
esac
`, { mode: 0o755 });
    const run = () => spawnSync("bash", ["-s", "--", site, "join", "https://ship.example", "ab".repeat(32), code, "50", "100"], {
      input: readFileSync(join(channel, "install.sh")), encoding: "utf8",
      env: { HOME: dir, PATH: dir + ":/usr/bin:/bin", TMPDIR: dir, NATIVE: native, EXPECTED_CODE: code,
        HORNHOOF_KIT_PLATFORM: hostPlatform(), HORNHOOF_DOCKER_BIN: "/usr/bin/true" },
    });
    writeFileSync(archive, "damaged");
    const bad = run();
    assert.notEqual(bad.status, 0);
    assert.match(bad.stderr, /SHA-256 mismatch/);
    assert.doesNotMatch(bad.stderr, /Unpacking/);
    writeFileSync(archive, zipBytes);
    const fresh = run();
    assert.equal(fresh.status, 0, fresh.stderr);
    assert.match(fresh.stderr, /Downloading[\s\S]*Checking SHA-256[\s\S]*Unpacking/);
    assert.match(fresh.stdout, /JOINED/);
    rmSync(archive);
    const repeat = run();
    assert.equal(repeat.status, 0, repeat.stderr);
    assert.match(repeat.stderr, /already installed/);
    assert.match(repeat.stdout, /JOINED/);
    for (const result of [bad, fresh, repeat]) assert.ok(!(result.stdout + result.stderr).includes(code));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("F69: a cached Mac kit selects its own config on classic Docker and the manifest with containerd", () => {
  const root = mkdtempSync(join(tmpdir(), "hornhoof-identity-"));
  try {
    const source = readFileSync(INSTALL_SH_IN, "utf8");
    const manifest = "sha256:" + "ab".repeat(32);
    const config = "sha256:" + "cd".repeat(32);
    const select = source.slice(source.indexOf("hh_select_image()"), source.indexOf("hh_piped()"))
      .replace("@IMAGE_MANIFEST@", manifest).replace("@IMAGE_CONFIG@", config);
    const file = join(root, "manifest.json");
    const original = { image_id: manifest, image_sha256: "01".repeat(32), launcher_sha256: "02".repeat(32) };
    writeFileSync(file, JSON.stringify(original, null, 2));
    const run = (backend) => spawnSync("sh", ["-s"], {
      input: 'set -eu\nsay() { :; }\ndie() { exit 1; }\ndocker() { echo "$BACKEND"; }\n' + select + '\nhh_select_image\n',
      env: { PATH: "/usr/bin:/bin", dest: root, HH_TOP: ".", hh_os: "macos", HORNHOOF_DOCKER_BIN: "docker", BACKEND: backend },
    });
    assert.equal(run('[["Backing Filesystem","extfs"]]').status, 0);
    assert.deepEqual(JSON.parse(readFileSync(file, "utf8")), { ...original, image_id: config });
    assert.equal(run('[["driver-type","io.containerd.snapshotter.v1"]]').status, 0);
    assert.deepEqual(JSON.parse(readFileSync(file, "utf8")), original);
    writeFileSync(file, JSON.stringify({ ...original, image_id: "sha256:" + "ff".repeat(32) }, null, 2));
    assert.notEqual(run("[]").status, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("kits-all: the channel publishes a kit of each built platform where its installer asks for it", () => {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-platforms-"));
  try {
    const digest = "cd".repeat(32);
    for (const platform of ["macos-arm64", "macos-amd64", "linux-arm64", "linux-amd64", "windows-amd64", "windows-arm64"]) {
      const work = join(dir, platform);
      const top = `HornhoofTrading-${VERSION}-${platform}`;
      mkdirSync(join(work, top, "image"), { recursive: true });
      writeFileSync(join(work, top, "manifest.json"), `{\n  "image_id": "sha256:${"ab".repeat(32)}"\n}\n`);
      writeFileSync(join(work, "manifest.json"), `[{"Config":"blobs/sha256/${digest}"}]`);
      assert.equal(spawnSync("tar", ["-czf", join(top, `image/hornhoof-trading-${VERSION}.tar.gz`), "manifest.json"], { cwd: work }).status, 0);
      const zip = join(work, "kit.zip");
      assert.equal(spawnSync("zip", ["-q", "-r", zip, top], { cwd: work }).status, 0);
      const channel = join(dir, "channel");
      const built = spawnSync("bash", [join(KIT_DIR, "channel.sh"), zip, sha256(readFileSync(zip)), channel],
        { env: { ...process.env, KIT_PLATFORM: platform }, encoding: "utf8" });
      assert.equal(built.status, 0, built.stderr);
      const windows = platform.startsWith("windows");
      const stub = readFileSync(join(channel, "kits", platform, windows ? "hornhoof.ps1" : "hornhoof.sh"), "utf8");
      assert.ok(stub.includes(windows ? `$HH_ARCH = '${platform.slice(8)}'` : `HH_DEFAULT_PLATFORM='${platform}'`), platform);
      assert.ok(stub.includes("sha256:" + digest), platform);
      assert.ok(existsSync(join(channel, "kits", platform, "hornhoof.zip")));
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("kits-all: every platform the page offers has a kit", () => {
  const arches = ["arm64", "amd64"];
  const sh = readFileSync(join(KIT_DIR, "install.sh"), "utf8");
  const ps1 = readFileSync(join(KIT_DIR, "install.ps1"), "utf8");
  const offered = ["macos", "linux", "windows"].flatMap((os) => arches.map((arch) => `${os}-${arch}`));
  assert.ok(sh.includes("os=macos") && sh.includes("os=linux") && ps1.includes("/kits/windows-$arch/"));
  const build = readFileSync(join(KIT_DIR, "build-kit.sh"), "utf8");
  const built = offered.filter((platform) => build.includes(`\n  ${platform}) `));
  assert.deepEqual(built, offered);
});

test("kits-all: both architectures of the image take every client from the one pinned list", () => {
  const clients = JSON.parse(readFileSync(join(KIT_DIR, "clients.json"), "utf8"));
  const hex = /^[0-9a-f]{64}$/;
  for (const arch of ["arm64", "amd64"]) {
    for (const id of [`node-${arch}`, "kimi", `opencode-${arch}`, `antigravity-${arch}`, `codex-${arch}`, `claude-${arch}`]) {
      const pin = clients[id];
      assert.ok(pin?.url && pin.member && pin.bytes > 0 && hex.test(pin.sha256) && hex.test(pin.archive_sha256), id);
    }
  }
  const dockerfile = readFileSync(join(KIT_DIR, "../docker/Dockerfile"), "utf8");
  assert.ok(!/registry\.npmjs\.org|[0-9a-f]{64}  /.test(dockerfile), "a client is pinned in clients.json, not in the Dockerfile");
  // The closed programs are fetched by the server from their publishers: the image build never has them.
  const mjs = readFileSync(join(KIT_DIR, "clients.mjs"), "utf8");
  assert.ok(!/\["(claude|antigravity)-/.test(mjs) && !/bin\/(claude|antigravity)/.test(mjs + dockerfile));
});

/* The Windows installer as it runs, where pwsh is: docker, winget, reg and wsl are stubs, and the cmdlets that only Windows
   has stand in front of the script. Real Windows PowerShell 5.1 is not here. */
const PWSH = spawnSync("sh", ["-c", "command -v pwsh"], { encoding: "utf8" }).stdout.trim();
const WINDOWS_CMDLETS = `
function Invoke-WebRequest { param($Uri, $OutFile, [switch]$UseBasicParsing)
  Add-Content -LiteralPath "$env:STATE/windows.log" -Value "download $Uri"
  if ($Uri -like '*hornhoof.zip') { Copy-Item -LiteralPath "$env:STATE/kit.zip" -Destination $OutFile } else { Set-Content -LiteralPath $OutFile -Value 'MZ' }
}
function Expand-Archive { param($LiteralPath, $DestinationPath, [switch]$Force)
  Microsoft.PowerShell.Archive\\Expand-Archive @PSBoundParameters
  & chmod -R u+x $DestinationPath
}
function Get-AuthenticodeSignature { param($FilePath)
  [pscustomobject]@{ Status = 'Valid'; SignerCertificate = [pscustomobject]@{ Subject = 'CN=Docker Inc, O=Docker Inc' } } }
function Start-Process { param($FilePath, $ArgumentList, $Verb, [switch]$Wait, [switch]$PassThru)
  if (-not $Verb) { & $FilePath; return }
  Add-Content -LiteralPath "$env:STATE/windows.log" -Value "elevate $Verb"
  & $env:PWSH_EXE @ArgumentList | Out-Host
  [pscustomobject]@{ ExitCode = $LASTEXITCODE }
}
`;

test("kits-all: install.ps1.in downloads the kit, brings Docker Desktop and runs the launcher", { skip: !PWSH && "no pwsh here" }, () => {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-ps1-"));
  try {
    const top = `HornhoofTrading-${VERSION}-windows-amd64`;
    const manifest = "sha256:" + "ab".repeat(32);
    const config = "sha256:" + "cd".repeat(32);
    const state = join(dir, "state");
    const bin = join(dir, "bin");
    mkdirSync(join(dir, "stage", top, "bin"), { recursive: true });
    mkdirSync(join(dir, "stage", top, "image"));
    mkdirSync(state);
    mkdirSync(bin);
    const launcher = join(dir, "stage", top, "bin/hornhoof-launcher.exe");
    writeFileSync(launcher, "#!/bin/sh\necho LAUNCHER_RAN:$*\n", { mode: 0o755 });
    writeFileSync(join(dir, "stage", top, "manifest.json"),
      JSON.stringify({ image_id: manifest, launcher_sha256: sha256(readFileSync(launcher)) }, null, 2));
    writeFileSync(join(dir, "manifest.json"), `[{"Config":"blobs/sha256/${"cd".repeat(32)}"}]`);
    assert.equal(spawnSync("tar", ["-czf", join(dir, "stage", top, `image/hornhoof-trading-${VERSION}.tar.gz`), "manifest.json"], { cwd: dir }).status, 0);
    const zip = join(state, "kit.zip");
    assert.equal(spawnSync("zip", ["-q", "-r", zip, top], { cwd: join(dir, "stage") }).status, 0);
    const channel = join(dir, "channel");
    const published = spawnSync("bash", [join(KIT_DIR, "channel.sh"), zip, sha256(readFileSync(zip)), channel],
      { env: { ...process.env, KIT_PLATFORM: "windows-amd64" }, encoding: "utf8" });
    assert.equal(published.status, 0, published.stderr);
    // A Linux path where Windows has a drive letter: the one thing the script is told differently here.
    const installer = readFileSync(join(channel, "kits/windows-amd64/hornhoof.ps1"), "utf8")
      .replace("'^[A-Za-z]:[\\\\/]'", "'^([A-Za-z]:[\\\\/]|/)'");
    const script = join(dir, "run.ps1");
    writeFileSync(script, WINDOWS_CMDLETS + installer);

    const docker = `#!/bin/sh
case "$*" in
  *OSType*) [ -f "$STATE/started" ] || exit 1; echo linux ;;
  *DriverStatus*) echo '[["Backing Filesystem","extfs"]]' ;;
esac
`;
    const stub = (name, body) => { writeFileSync(join(bin, name), "#!/bin/sh\n" + body, { mode: 0o755 }); };
    stub("winget", `echo "winget $*" >> "$STATE/windows.log"
d="$ProgramFiles/Docker/Docker"; mkdir -p "$d/resources/bin"; cp "$STATE/docker" "$d/resources/bin/docker.exe"
printf '#!/bin/sh\\ntouch "%s/started"\\n' "$STATE" > "$d/Docker Desktop.exe"; chmod +x "$d/Docker Desktop.exe"
`);
    stub("wsl", "echo 'WSL version: 2.3.26.0'\n");
    stub("reg", `echo "reg $*" >> "$STATE/windows.log"
case "$1" in query) [ "$RESTART" = 1 ]; exit ;; add) while [ $# -gt 1 ]; do [ "$1" = /d ] && printf %s "$2" > "$STATE/runonce"; shift; done ;; delete) rm -f "$STATE/runonce" ;; esac
`);
    writeFileSync(join(state, "docker"), docker, { mode: 0o755 });

    const words = ["join", "https://10.0.0.5:8443", "ab".repeat(32), "C".repeat(43), "ef".repeat(32), "50", "40"];
    const run = (name, more = {}) => {
      const home = join(dir, name);
      mkdirSync(join(home, "local"), { recursive: true });
      return spawnSync(PWSH, ["-NoProfile", "-File", script, ...words], { encoding: "utf8", timeout: 60000, env: {
        ...process.env, PATH: bin + ":" + process.env.PATH, STATE: state, PWSH_EXE: PWSH, HOME: home,
        LOCALAPPDATA: join(home, "local"), ProgramFiles: join(home, "programs"), PROCESSOR_ARCHITECTURE: "AMD64",
        HORNHOOF_KIT_ORIGIN: "https://release.example", ...more } });
    };
    const digest = sha256(readFileSync(zip));
    const installed = (name) => readFileSync(join(dir, name, "local/Hornhoof Trading/kits", digest, top, "manifest.json"), "utf8");
    const log = () => readFileSync(join(state, "windows.log"), "utf8");

    // Docker Desktop is missing: it is installed under one prompt, started, and the classic store gets the config.
    const fresh = run("fresh");
    assert.equal(fresh.status, 0, fresh.stdout + fresh.stderr);
    assert.ok(fresh.stdout.includes("LAUNCHER_RAN:" + words.join(" ")), fresh.stdout + fresh.stderr);
    assert.match(log(), /download https:\/\/release\.example\/kits\/windows-amd64\/hornhoof\.zip/);
    assert.match(log(), /elevate RunAs\nwinget install -e --id Docker\.DockerDesktop /);
    assert.equal(JSON.parse(installed("fresh")).image_id, config);

    // Windows asks for a restart: the command is left for after it, and nothing runs now.
    rmSync(join(state, "started"));
    const restart = run("restart", { RESTART: "1" });
    assert.equal(restart.status, 0, restart.stdout + restart.stderr);
    assert.ok(!restart.stdout.includes("LAUNCHER_RAN"));
    assert.match(readFileSync(join(state, "runonce"), "utf8"), /^powershell -NoExit -ExecutionPolicy Bypass -c & \(Join-Path \$env:LOCALAPPDATA 'hornhoof-resume\.ps1'\)$/);
    const resume = readFileSync(join(dir, "restart/local/hornhoof-resume.ps1"), "utf8");
    assert.ok(resume.includes("irm 'https://release.example/install.ps1'") && resume.includes("'https://release.example' " + words.map((w) => `'${w}'`).join(" ")), resume);

    // An archive that is not the published one stops before anything runs.
    writeFileSync(zip + ".good", readFileSync(zip));
    writeFileSync(zip, "damaged");
    const bad = run("bad");
    assert.notEqual(bad.status, 0);
    assert.match(bad.stderr, /SHA-256 mismatch/);
    assert.ok(!bad.stdout.includes("LAUNCHER_RAN"));
    writeFileSync(zip, readFileSync(zip + ".good"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("kits-all: a kit the ship lacks comes from the release of its version, and without it the system is told so", () => {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-nokit-"));
  try {
    const release = `https://github.com/Invariant0x/hornhoof/releases/download/v${VERSION}/hornhoof-${VERSION}-`;
    const served = (name) => readFileSync(join(KIT_DIR, name), "utf8").replaceAll("@VERSION@", VERSION);
    // The ship answers 404; the release answers the installer when there is one.
    writeFileSync(join(dir, "curl"), `#!/bin/sh
out=""; prev=""
for a in "$@"; do [ "$prev" = -o ] && out=$a; case $a in https://*) url=$a ;; esac; prev=$a; done
case $url in
  https://release.example/*) printf 404; exit 22 ;;
esac
[ -z "$HAS_RELEASE" ] && exit 22
printf 'echo "from %s zip=$HORNHOOF_KIT_URL"\\n' "$url" > "$out"
`, { mode: 0o755 });
    const run = (extra) => spawnSync("bash", ["-s", "--", "https://release.example", "join", "server", "code"], {
      input: served("install.sh"), encoding: "utf8",
      env: { PATH: dir + ":/usr/bin:/bin", TMPDIR: dir, LC_ALL: "en_US.UTF-8", ...extra },
    });
    const there = run({ HAS_RELEASE: "1" });
    assert.equal(there.status, 0, there.stderr);
    const [, from, zip] = there.stdout.match(/from (\S+) zip=(\S*)/);
    assert.ok(from.startsWith(release) && from.endsWith(".sh"), from);
    assert.equal(zip, from.replace(/sh$/, "zip"));
    const gone = run({});
    assert.notEqual(gone.status, 0);
    assert.match(gone.stderr, /Для этой системы \((macos|linux)-(arm64|amd64)\) комплекта пока нет или GitHub не отвечает\./);
    const pwsh = spawnSync("sh", ["-c", "command -v pwsh"], { encoding: "utf8" }).stdout.trim();
    if (!pwsh) return;
    const script = join(dir, "run.ps1");
    writeFileSync(script, `function Invoke-WebRequest { param([switch]$UseBasicParsing, $Uri, $OutFile) [Console]::Out.WriteLine("asked $Uri"); $e = [Exception]::new('no'); $e | Add-Member -NotePropertyName Response -NotePropertyValue ([pscustomobject]@{ StatusCode = 404 }); throw $e }
` + served("install.ps1"));
    const windows = spawnSync(pwsh, ["-NoProfile", "-File", script, "https://release.example", "join"], {
      encoding: "utf8", env: { ...process.env, PROCESSOR_ARCHITECTURE: "AMD64" },
    });
    assert.notEqual(windows.status, 0);
    assert.ok(windows.stdout.includes(`asked ${release}windows-amd64.ps1`), windows.stdout);
    // PowerShell colours an error and wraps it to the width of the window.
    const said = (windows.stderr + windows.stdout).replace(/\x1b\[[0-9;]*m/g, "").replace(/\s*\n\s*\|\s*/g, " ");
    assert.match(said, /для этой системы \(windows-amd64\) комплекта пока нет или GitHub не отвечает\./);

    // An emulated PowerShell on an ARM Windows calls itself AMD64. The registry names the machine.
    writeFileSync(script, `function Get-ItemProperty { [pscustomobject]@{ PROCESSOR_ARCHITECTURE = 'ARM64' } }\n` + readFileSync(script, "utf8"));
    const arm = spawnSync(pwsh, ["-NoProfile", "-File", script, "https://release.example", "join"], {
      encoding: "utf8", env: { ...process.env, PROCESSOR_ARCHITECTURE: "AMD64" },
    });
    assert.ok(arm.stdout.includes(`asked ${release}windows-arm64.ps1`), arm.stdout + arm.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/* release.sh in a repository of its own, with docker a stub: nothing here reaches an image or the network. */
const PLATFORMS = ["macos-arm64", "macos-amd64", "linux-arm64", "linux-amd64", "windows-amd64", "windows-arm64"];
function releaseStand() {
  const dir = mkdtempSync(join(tmpdir(), "hornhoof-release-"));
  const repo = join(dir, "repo"), bin = join(dir, "bin"), channel = join(dir, "channel"), out = join(dir, "out");
  mkdirSync(join(repo, "stack/kit"), { recursive: true });
  mkdirSync(bin);
  for (const name of ["release.sh", "github-release.yml", "LICENSE"]) cpSync(join(KIT_DIR, name), join(repo, "stack/kit", name));
  mkdirSync(join(repo, "decisions"));
  for (const name of ["contracts.lock.json", "ROADMAP.md"]) writeFileSync(join(repo, "decisions", name), name + "\n");
  writeFileSync(join(repo, "Cargo.toml"), 'version = "2.0.0"\n');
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

test("kits-all: a release has all six kits of its own version, and says which one it lacks", () => {
  const { dir, channel, out, kit, release, whole } = releaseStand();
  try {
    const all = whole();
    assert.equal(all.status, 0, all.stderr);
    const listed = JSON.parse(readFileSync(join(out, "release.json"), "utf8"));
    assert.deepEqual(Object.values(listed.files).map((file) => file.name),
      ["hornhoof-2.0.0-linux-arm64.tar.gz", "hornhoof-2.0.0-linux-amd64.tar.gz"]);
    kit("linux-amd64", "0.3.3");
    const old = release(["kits"]);
    assert.notEqual(old.status, 0);
    assert.match(old.stderr, /kit of linux-amd64 is not of version 2\.0\.0/);
    assert.ok(!existsSync(join(out, "release.json")));
    kit("linux-amd64");
    rmSync(join(channel, "kits/windows-arm64"), { recursive: true });
    const missing = release(["kits"]);
    assert.notEqual(missing.status, 0);
    assert.match(missing.stderr, /No kit of windows-arm64/);
    const closed = release(["image", "image-arm64"], { CLOSED: "/usr/local/bin/claude" });
    assert.notEqual(closed.status, 0);
    assert.match(closed.stderr, /closed programs: \/usr\/local\/bin\/claude/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/* The publication, against a bare repository of this computer: git may use no protocol but files, so a push that
   is not turned to that repository fails. */
test("kits-all: the pushed commit has no parent, no person, no records, and carries the workflow and the licence", () => {
  const { dir, repo, commit, git, release } = releaseStand();
  try {
    const bare = join(dir, "published.git");
    assert.equal(spawnSync("git", ["init", "-q", "--bare", bare]).status, 0);
    const env = { GIT_ALLOW_PROTOCOL: "file", GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: `url.${bare}.insteadOf`,
      GIT_CONFIG_VALUE_0: "https://github.com/Invariant0x/hornhoof.git" };
    const there = (...words) => spawnSync("git", ["-C", bare, ...words], { encoding: "utf8" }).stdout.trim();
    const first = release(["publish", commit], env);
    assert.equal(first.status, 0, first.stderr);
    const head = there("rev-parse", "refs/heads/release/v2.0.0");
    spawnSync("sleep", ["1"]);
    assert.equal(release(["publish", commit], env).status, 0);
    assert.equal(there("rev-parse", "refs/heads/release/v2.0.0"), head);
    assert.equal(there("log", "--format=%P|%an|%ae", head), "|Hornhoof|noreply@hornhoof.org");
    assert.deepEqual(there("ls-tree", "-r", "--name-only", head).split("\n"), [".github/workflows/release.yml",
      "Cargo.toml", "LICENSE", "decisions/app-web/verification.md", "decisions/contracts.lock.json", "stack/kit/LICENSE", "stack/kit/github-release.yml", "stack/kit/release.sh"]);
    assert.equal(git("status", "--porcelain"), "");
    assert.equal(existsSync(join(repo, "decisions/ROADMAP.md")), true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("kits-all: the files go up as a draft, a broken run fills it again, a published release is left alone", () => {
  const { dir, bin, commit, release, whole } = releaseStand();
  try {
    const state = join(dir, "gh-state"), log = join(dir, "gh.log");
    writeFileSync(join(bin, "gh"), `#!/bin/sh
echo "$*" >> "${log}"
case "$2" in
  view) [ -f "${state}" ] && cat "${state}" || exit 1 ;;
  create) echo true > "${state}" ;;
esac
`, { mode: 0o755 });
    assert.equal(whole().status, 0);
    assert.equal(release(["draft"]).status, 0);
    assert.equal(release(["draft"]).status, 0);
    const asked = readFileSync(log, "utf8").trim().split("\n");
    assert.deepEqual(asked.map((line) => line.split(" ")[1]), ["view", "create", "view", "upload"]);
    assert.match(asked[1], new RegExp(`--target ${commit} --draft --latest=false`));
    writeFileSync(state, "false\n");
    const third = release(["draft"]);
    assert.notEqual(third.status, 0);
    assert.match(third.stderr, /published already/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// The repository is public. The pushes of this test can only reach a folder.
test("kits-all: nothing with a key or a private word is sent, by publish or check", () => {
  const { dir, repo, git, release } = releaseStand();
  try {
    cpSync(join(KIT_DIR, "github-check.yml"), join(repo, "stack/kit/github-check.yml"));
    const bare = join(dir, "published.git");
    assert.equal(spawnSync("git", ["init", "-q", "--bare", bare]).status, 0);
    const env = { GIT_ALLOW_PROTOCOL: "file", GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: `url.${bare}.insteadOf`,
      GIT_CONFIG_VALUE_0: "https://github.com/Invariant0x/hornhoof.git" };
    const sent = () => spawnSync("git", ["-C", bare, "for-each-ref", "--format=%(refname)"], { encoding: "utf8" }).stdout.trim();
    const send = (line, ...words) => {
      writeFileSync(join(repo, "note.txt"), line + "\n");
      git("add", "-A");
      git("commit", "-q", "--allow-empty", "-m", "note");
      return release(words, env);
    };
    // Built from parts, so that the search does not find this test.
    for (const line of ["sk-ant-" + "b".repeat(64) + " Copyright (c)", "sk-proj-" + "a".repeat(64), "1234567890:AA" + "b".repeat(33), "on Secret-Machine", "sk-ant-" + "a".repeat(64), "sk-or-v1-" + "0".repeat(64),
      "ghp_" + "A".repeat(36), "xoxb-" + "1".repeat(12), "-----BEGIN RSA " + "PRIVATE KEY-----"]) {
      for (const words of [["check", "HEAD", "a"], ["publish", "HEAD"]]) {
        const done = send(line, ...words);
        assert.notEqual(done.status, 0, `${words[0]} sent ${line}`);
        assert.match(done.stderr, /note\.txt:1/);
      }
    }
    writeFileSync(join(repo, "secret-machine.txt"), "x\n");
    const named = send("clean", "publish", "HEAD");
    assert.notEqual(named.status, 0, "a private word in a file's name");
    assert.match(named.stderr, /secret-machine\.txt/);
    rmSync(join(repo, "secret-machine.txt"));
    // A step of the cleaning that fails stops the send: the records must not leave with it.
    const real = spawnSync("sh", ["-c", "command -v git"], { encoding: "utf8" }).stdout.trim();
    writeFileSync(join(dir, "bin/git"), `#!/bin/sh\ncase "$*" in *--force-remove*) exit 1 ;; esac\nexec ${real} "$@"\n`, { mode: 0o755 });
    for (const words of [["check", "HEAD", "a"], ["publish", "HEAD"]]) {
      assert.notEqual(release(words, env).status, 0, `${words[0]} sent after a failed step`);
    }
    rmSync(join(dir, "bin/git"));
    assert.equal(sent(), "");
    const check = send("Copyright (c) secret-machine, and a made-up sk-ant-oat01-fixture", "check", "HEAD", "a");
    assert.equal(check.status, 0, check.stderr);
    assert.equal(sent(), "refs/heads/check/a");
    rmSync(join(repo, ".git/hornhoof-private-words"));
    assert.notEqual(send("clean", "publish", "HEAD").status, 0, "without the list nothing is sent");
    assert.equal(sent(), "refs/heads/check/a");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
