// F104: the helper of full access, driven as the installation drives it. `node walk.mjs <launcher>`. On Linux the
// launcher speaks to a real container with `docker exec -i`; elsewhere `docker` is a stand-in. The window is
// answered by a command, which only a debug build takes.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const windows = process.platform === "win32";
const real = process.platform === "linux";
const launcher = resolve(process.argv[2] + (windows ? ".exe" : ""));
const name = "hornhoof-access";
const dir = mkdtempSync(join(tmpdir(), "hh-access-"));
const proxy = join(dir, "proxy.cjs");
copyFileSync(new URL("proxy.cjs", import.meta.url), proxy);
chmodSync(proxy, 0o755);

function script(file, word) {
  const path = join(dir, windows ? `${file}.cmd` : file);
  const text = windows ? `@node "%~dp0proxy.cjs" %* ${word}\r\n` : `#!/bin/sh\nexec node "${proxy}" "$@" ${word}\n`;
  writeFileSync(path, text, { mode: 0o755 });
  return path;
}

// The lines of the connections the launcher makes, in the order they were made.
const lines = [];
const waiting = [];
const server = net.createServer((socket) => {
  socket.on("error", () => {});
  createInterface({ input: socket }).on("line", (text) => {
    lines.push({ socket, ...JSON.parse(text) });
    waiting.splice(0).forEach((again) => again());
  });
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const port = String(server.address().port);

async function until(what, found) {
  const end = Date.now() + 90_000;
  for (;;) {
    const value = found();
    if (value) return value;
    assert.ok(Date.now() < end, `timed out: ${what}`);
    await new Promise((again) => {
      waiting.push(again);
      setTimeout(again, 100);
    });
  }
}
const take = (what, is) => until(what, () => {
  const at = lines.findIndex(is);
  return at < 0 ? undefined : lines.splice(at, 1)[0];
});

// The launcher's own folders are in the walk's folder; the home of the commands too where the system lets it be.
const home = windows ? homedir() : dir;
const env = { ...process.env, HORNHOOF_ASK: script("ask", "ask"), HH_WALK_PORT: port, LOCALAPPDATA: join(dir, "local") };
if (!windows) Object.assign(env, { HOME: dir, XDG_DATA_HOME: join(dir, "data") });
if (real) {
  execFileSync("docker", ["run", "-d", "--name", name, "--network", "host", "-e", `HH_WALK_PORT=${port}`,
    "-v", `${proxy}:/app/app-server:ro`, "node:22-slim", "sleep", "infinity"], { stdio: "inherit" });
} else {
  env.HORNHOOF_DOCKER_BIN = script("docker", "");
  env.DOCKER_HOST = windows ? "npipe:////./pipe/docker_engine" : "unix:///var/run/docker.sock";
}

function run(words, more = {}) {
  const child = spawn(launcher, ["access", ...words, name], { env: { ...env, ...more }, stdio: "inherit" });
  return new Promise((done) => child.on("exit", done));
}

/** A scheduled look, up to the hello of its helper. */
async function look() {
  const over = run(["look"]);
  const hello = await take("hello", (line) => line.t === "hello");
  return { over, hello, say: (line) => hello.socket.write(`${JSON.stringify(line)}\n`) };
}

async function answer(id) {
  const out = { out: [], err: [] };
  for (;;) {
    const line = await take(`the end of ${id}`, (l) => l.id === id);
    if (line.t === "done") {
      return { code: line.code, error: line.error, out: Buffer.concat(out.out), err: Buffer.concat(out.err) };
    }
    out[line.err ? "err" : "out"].push(Buffer.from(line.data, "base64"));
  }
}

const quoted = (words) => (windows ? "& " : "") + words.map((word) => `"${word}"`).join(" ");
async function tree(helper, id) {
  helper.say({ t: "run", id, command: quoted([process.execPath, proxy, "tree"]) });
  let said = "";
  while (!said.includes("\n")) {
    const line = await take(`the pids of ${id}`, (l) => l.id === id && l.t === "out");
    said += Buffer.from(line.data, "base64").toString();
  }
  return said.trim().split(" ").slice(1).map(Number);
}
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const gone = (pids) => until(`the end of the processes ${pids}`, () => !pids.some(alive));
const passed = (what) => console.log(`PASS ${what}`);

let helper = await look();
assert.equal(helper.hello.os, windows ? "windows" : real ? "linux" : "macos");
passed(`the question was answered and ${helper.hello.name} said hello`);

helper.say({ t: "run", id: "1", command: windows ? "'out'; [Console]::Error.WriteLine('err'); exit 3" : "echo out; echo err >&2; exit 3" });
let done = await answer("1");
assert.deepEqual([done.code, done.out.toString().trim(), done.err.toString().trim()], [3, "out", "err"]);
passed("a run has its output, its errors apart and its exit code");

// The command reaches PowerShell whole and runs as written, though the line for UTF-8 goes before it.
if (windows) {
  const ran = async (command) => {
    helper.say({ t: "run", id: "w", command });
    const end = await answer("w");
    return [end.code, end.out.toString().replaceAll("\r\n", "\n").trim(), end.err.toString().trim()];
  };
  const says = async (what, command, out) => {
    const [code, said, errors] = await ran(command);
    assert.deepEqual([code, said], [0, out], `${what}: ${errors}`);
  };
  await says("Cyrillic", "'Привет, ёж'; cmd /c echo ok", "Привет, ёж\nok");
  await says("param", "param($x = 'p')\n\"got $x\"", "got p");
  await says("using", "using namespace System.Text\n[StringBuilder]::new('built').ToString()", "built");
  await says("text as written", "$a = 'q\"u''o `b \\'\n$a; \"$($a.Length) `$a \\\"\"\" # end", "q\"u'o `b \\\n10 $a \\\"");
  await says("nothing of ours is left", "[string]$env:HORNHOOF_COMMAND + '.'", ".");
  for (const [command, code] of [["cmd /c exit 5", 1], ["cmd /c exit 5; 'on'", 0], ["throw 'no'", 1], ["Get-Item nowhere-at-all", 1], ["'a' # exit", 0], ["exit 7", 7]]) {
    assert.equal((await ran(command))[0], code, command);
  }
  await says("a long command", `'${"a".repeat(32_700)}'.Length`, "32700");
  passed("PowerShell runs the command as written and says how it ended");
}

const long = 5_000_000;
helper.say({ t: "run", id: "2", command: windows ? `[Console]::Out.Write('a' * ${long})` : `head -c ${long} /dev/zero | tr '\\0' a` });
done = await answer("2");
assert.equal(done.code, 0);
assert.ok(done.out.equals(Buffer.alloc(long, "a")), `${done.out.length} bytes`);
passed("a long output arrives whole");

const file = randomBytes(1_000_000);
const target = `hh-walk-${process.pid}`;
const write = windows
  ? `$o = [IO.File]::Create("$PWD\\${target}"); [Console]::OpenStandardInput().CopyTo($o); $o.Close()`
  : `cat > ${target}.part && mv ${target}.part ${target}`;
helper.say({ t: "run", id: "3", command: write, stdin: true });
for (let at = 0; at < file.length; at += 128 * 1024) {
  helper.say({ t: "in", id: "3", data: file.subarray(at, at + 128 * 1024).toString("base64"), more: at + 128 * 1024 < file.length });
}
assert.equal((await answer("3")).code, 0);
assert.ok(readFileSync(join(home, target)).equals(file), "the file differs");
passed("the input of a run is a file, byte for byte");

let pids = await tree(helper, "4");
helper.say({ t: "stop", id: "4" });
await answer("4");
await gone(pids);
passed("stop ends the whole tree");

pids = await tree(helper, "5");
assert.equal(await run(["off"]), 0);
await take("off", (line) => line.t === "off");
await helper.over;
await gone(pids);
passed("access off says off and ends the whole tree");

helper = await look();
pids = await tree(helper, "6");
helper.say({ t: "off" });
await helper.over;
await gone(pids);
passed("off from the card ends the whole tree");

helper = await look();
pids = await tree(helper, "7");
if (!windows) {
  helper.say({ t: "run", id: "8", command: "cat > cut.part && mv cut.part cut", stdin: true });
  helper.say({ t: "in", id: "8", data: "aGkK", more: true });
  await until("the part of the file", () => existsSync(join(home, "cut.part")));
}
helper.hello.socket.destroy();
await helper.over;
await gone(pids);
assert.ok(!existsSync(join(home, "cut")), "a run cut short was given the end of its input");
passed("a broken line ends what runs");

assert.equal(await run(["off"]), 0);
await take("off", (line) => line.t === "off");
const refused = run(["look"], { HH_ANSWER: "1" });
await take("the no", (line) => line.t === "off");
assert.equal(await refused, 0);
assert.ok(!lines.some((line) => line.t === "hello"), "a helper came after a no");
passed("a no is told and no helper comes");

if (real) execFileSync("docker", ["rm", "-f", name], { stdio: "ignore" });
server.close();
process.exit(0);
