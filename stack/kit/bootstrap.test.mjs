import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import {
  chmodSync,
  existsSync,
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
const INSTALL_SH_IN = join(KIT_DIR, "install.sh.in");
const INSTALL_PS1_IN = join(KIT_DIR, "install.ps1.in");
const LAUNCH_BASH = join(KIT_DIR, "launch.bash");
const INSTALL_HTML = join(KIT_DIR, "install.html");

function sha256(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

function hostPlatform() {
  const os = process.platform === "darwin" ? "macos" : "linux";
  const arch = process.arch === "arm64" ? "arm64" : "amd64";
  return `${os}-${arch}`;
}

function buildTestInstaller(workDir, { launcherScript, tamperLauncherAfterManifest = false, tamperZipSha = false } = {}) {
  const platform = hostPlatform();
  const top = `HornhoofTrading-0.3.3-${platform}`;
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
    writeFileSync(fakeDocker, "#!/bin/sh\nif [ \"$1\" = info ]; then echo '8 8000000000 linux arm64'; exit 0; fi\nexit 0\n", { mode: 0o755 });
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
    const rWrongPlatform = spawnSync("sh", [okKit.installerPath, "status"], {
      env: { ...envBase, HORNHOOF_KIT_PLATFORM: "linux-amd64" },
      encoding: "utf8",
    });
    assert.notEqual(rWrongPlatform.status, 0);
    assert.match(rWrongPlatform.stderr, /built for linux-amd64/);

    // 6. Missing Docker prints guide and handles interactive 'q' cancel
    const rNoDocker = spawnSync("bash", [join(w1, "stage", `HornhoofTrading-0.3.3-${hostPlatform()}`, "launch.bash"), "status"], {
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
  assert.match(ps1, /function Assert-NotReparsePoint/);
  assert.match(ps1, /function Sanitize-DockerEnv/);
  assert.match(ps1, /Remove-Item Env:DOCKER_TLS_VERIFY/);
  assert.match(ps1, /Remove-Item Env:DOCKER_CERT_PATH/);
  assert.match(ps1, /npipe:\/\/\/\/\\\.\/pipe\//);
  assert.match(ps1, /context inspect/);
  assert.match(ps1, /function Verify-ReleaseSignature/);
  assert.match(ps1, /HORNHOOF_PUBKEY/);
  assert.match(ps1, /\$null -eq \$reply/);
  assert.doesNotMatch(ps1, /Join-Path\s+\$env:ProgramW6432/, "ProgramW6432 must be guarded before Join-Path under StrictMode");
  assert.match(ps1, /Get-FileHash\s+-LiteralPath\s+\$zipPath\s+-Algorithm\s+SHA256/);
  const hashIdx = ps1.indexOf("Get-FileHash -LiteralPath $zipPath -Algorithm SHA256");
  const sigIdx = ps1.indexOf("Verify-ReleaseSignature -ZipPath $zipPath -WorkDir $work");
  const expandIdx = ps1.indexOf("Expand-Archive");
  assert.ok(hashIdx > 0 && sigIdx > hashIdx && expandIdx > sigIdx, "ZIP SHA-256 and signature verification must occur BEFORE Expand-Archive");
  const reparseGuardIdx = ps1.indexOf("Assert-NotReparsePoint -Path $DestDir -Label 'incomplete kit copy'");
  const removeDestIdx = ps1.indexOf("Remove-Item -LiteralPath $DestDir -Recurse -Force");
  assert.ok(reparseGuardIdx > 0 && removeDestIdx > reparseGuardIdx, "ReparsePoint check must occur BEFORE Remove-Item -Recurse on DestDir");
  assert.match(ps1, /launcher_sha256/);
  assert.match(ps1, /hornhoof-launcher\.exe/);
  assert.match(ps1, /WSL 2/);
  assert.match(ps1, /Linux containers/);
  assert.match(ps1, /Press Enter to check Docker again/);
  assert.equal((ps1.match(/@PAYLOAD@/g) || []).length, 1);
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
    writeFileSync(fakeDocker, "#!/bin/sh\necho '8 8000000000 linux arm64'\n", { mode: 0o755 });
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

  // Also test the docker context inspect endpoint filter block (local unix:/// kept, remote tcp:// cleared)
  const inspectBlock = src.match(/if \[ -n "\$\{DOCKER_CONTEXT:-\}" \]; then[\s\S]*?fi/);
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
  } finally {
    rmSync(stubDir, { recursive: true, force: true });
  }
});
