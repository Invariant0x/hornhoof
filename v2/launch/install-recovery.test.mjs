import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const WIN_SKIP = { skip: process.platform === 'win32' ? 'the Windows bootstrap is PowerShell' : false };

const MANAGER = `#!/bin/sh
printf 'MARKER %s\\n' "$*"
`;

const MANAGER_DIGEST = crypto.createHash('sha256').update(MANAGER).digest('hex');

const DOCKER_PINS = `
detect_system() {
  case "$(uname -s)" in
    Darwin) OS=darwin ;;
    *) OS=linux ;;
  esac
  ARCH=x86_64
}
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}
curl() {
  local out="\${@: -1}"
  case "\${FIXTURE_CURL_MODE:-ok}" in
    ok) printf '%s' "$FIXTURE_PAYLOAD" > "$out" ;;
    partial) printf 'PARTIAL-DOWNLOAD' > "$out"; return 22 ;;
    corrupt) printf 'CORRUPTED-BYTES' > "$out" ;;
    cancel) printf 'PARTIAL-DOWNLOAD' > "$out"; kill -TERM $$ ;;
    banned) printf 'curl must not be invoked on a cached rerun\\n' >&2; return 99 ;;
    *) return 98 ;;
  esac
}
`;

const script = readFileSync(new URL('./install.sh.in', import.meta.url), 'utf8')
  .replace('@DOCKER_PINS@', () => DOCKER_PINS)
  .replace('@DOCKER_SETUP@', `ensure_docker() { [ "$FIXTURE_CURL_MODE" != offline ] || fail 'docker daemon unavailable'; }`)
  .replace('@COMPOSE_SETUP@', 'find_compose() { COMPOSE=(docker compose); }')
  .replace('@BANNER@', 'Hornhoof recovery fixture')
  .replace('@DIGESTS@', `darwin-amd64|linux-amd64) digest='${MANAGER_DIGEST}' ;;`)
  .replace('@IMAGE_PINS@', 'hornhoof-fixture');

function sandbox(t) {
  const home = mkdtempSync(join(tmpdir(), 'hornhoof-recovery-'));
  t.after(() => rmSync(home, {recursive:true, force:true}));
  const file = join(home, 'install.sh');
  const dir = join(home, '.local', 'share', 'hornhoof-v2');
  const target = join(dir, 'hornhoofctl');
  writeFileSync(file, script);
  function run(mode, ...args) {
    const result = spawnSync('bash', [file, ...args], {
      env: {PATH:process.env.PATH, HOME:home, TERM:'dumb', FIXTURE_PAYLOAD:MANAGER, FIXTURE_CURL_MODE:mode},
      encoding: 'utf8', timeout: 30000,
    });
    assert.ifError(result.error);
    assert.deepEqual(readdirSync(dir), ['hornhoofctl'], 'only the installed executable should remain');
    return result;
  }
  return {dir, target, run};
}

test('fresh install forwards arguments and reuses the verified manager offline', WIN_SKIP, t => {
  const {target, run} = sandbox(t);
  const first = run('ok', 'create', 'demo');
  assert.equal(first.status, 0, first.stderr);
  assert.match(first.stdout, /MARKER create demo/);
  assert.equal(readFileSync(target, 'utf8'), MANAGER);
  const cached = run('banned', 'list');
  assert.equal(cached.status, 0, cached.stderr);
  assert.match(cached.stdout, /MARKER list/);
});

for (const [mode, status, message] of [
  ['offline', 1, /docker daemon/],
  ['partial', 1, /Download interrupted/],
  ['corrupt', 1, /checksum mismatch/],
  ['cancel', 143, null],
]) {
  test(`installer preserves the previous manager after ${mode} and supports retry`, WIN_SKIP, t => {
    const {dir, target, run} = sandbox(t);
    mkdirSync(dir, {recursive:true});
    const previous = '#!/bin/sh\necho OLD-MANAGER\n';
    writeFileSync(target, previous, {mode:0o700});
    const failed = run(mode, 'list');
    assert.equal(failed.status, status, failed.stderr);
    if (message) assert.match(failed.stderr, message);
    assert.equal(readFileSync(target, 'utf8'), previous);
    const retry = run('ok', 'list');
    assert.equal(retry.status, 0, retry.stderr);
    assert.match(retry.stdout, /MARKER list/);
    assert.equal(readFileSync(target, 'utf8'), MANAGER);
  });
}
