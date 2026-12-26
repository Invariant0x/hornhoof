// The kit on a person's computer that is not Linux: the installer of a release, the launcher's commands, the
// join line of the ship's card and the clearing after a disconnect, on GitHub's Windows and Intel Mac with a
// real Docker engine and the real image. `node walk.mjs CHANNEL`, CHANNEL as channel.sh writes it; TLS_KEY and
// TLS_CERT name a certificate of localhost that this computer trusts. On Windows WSL names the distribution
// whose dockerd the pipe reaches and RELAY the program that gives it Docker Desktop's pipe.
import { spawn } from "node:child_process";
import fs from "node:fs";
import https from "node:https";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { installerLine } from "../../../src/platform/web/installer.ts";

const windows = process.platform === "win32";
const channel = path.resolve(process.argv[2]);
const here = path.dirname(fileURLToPath(import.meta.url));
const dir = fs.mkdtempSync(path.join(tmpdir(), "hh-desktop-"));
const platform = windows ? "windows-amd64" : "macos-amd64";
const installer = windows ? "hornhoof.ps1" : "hornhoof.sh";
const data = windows
  ? path.join(process.env.LOCALAPPDATA, "Hornhoof Trading")
  : path.join(homedir(), "Library/Application Support/Hornhoof Trading");
const SITE = "https://localhost:8443";
const ENV = { ...process.env, HORNHOOF_NO_OPEN: "1", HORNHOOF_KIT_ORIGIN: SITE };

// The ship's site: what it carries of the kit, and one archive cut short.
const archive = path.join(channel, "kits", platform, "hornhoof.zip");
const site = https.createServer({ key: fs.readFileSync(process.env.TLS_KEY), cert: fs.readFileSync(process.env.TLS_CERT) }, (request, response) => {
  console.log(`  site: ${request.method} ${request.url}`);
  const broken = request.url === "/broken.zip";
  const file = broken ? archive : path.join(channel, path.normalize(request.url));
  if (!file.startsWith(channel) || !fs.existsSync(file)) return void response.writeHead(404).end();
  const size = broken ? 1 << 20 : fs.statSync(file).size;
  response.writeHead(200, { "content-type": "application/octet-stream", "content-length": size });
  fs.createReadStream(file, { end: size - 1 }).pipe(response);
});
await new Promise((done) => site.listen(8443, done));

let failed = 0;
const started = Date.now();
function point(what, good, saw) {
  console.log(`${good ? "PASS" : "FAIL"} ${what} [${Math.round((Date.now() - started) / 1000)}s]`);
  if (!good) failed += 1;
  if (!good && saw !== undefined) console.log(`  saw: ${String(saw).slice(-3000)}`);
  return good;
}
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** A command, its two outputs as one text; `watch` sees the text as it grows and may answer. */
function run(command, args, { env = ENV, input, watch, timeout = 240_000 } = {}) {
  console.log(`> ${command} ${args.join(" ").slice(0, 200)}`);
  return new Promise((done) => {
    const child = spawn(command, args, { env, windowsHide: true });
    let text = "";
    const take = (part) => {
      text += part;
      process.stdout.write(part);
      watch?.(text, child.stdin);
    };
    child.stdout.on("data", take);
    child.stderr.on("data", take);
    child.stdin.on("error", () => {});
    const clock = setTimeout(() => child.kill(), timeout);
    child.on("error", (error) => done({ code: -1, text: String(error) }));
    child.on("close", (code) => {
      clearTimeout(clock);
      done({ code: code ?? -1, text });
    });
    if (input !== undefined) child.stdin.end(input);
    else if (!watch) child.stdin.end();
  });
}
const docker = (args, options) => run("docker", args, options);
const out = async (args) => (await docker(args)).text.trim();

// The installer as a person has it: the file of the release, in a folder of their own.
const script = path.join(dir, installer);
fs.copyFileSync(path.join(channel, "kits", platform, installer), script);
function kit(args, { shell = windows ? "powershell" : "bash", env = {}, ...options } = {}) {
  const words = windows ? ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, ...args] : [script, ...args];
  return run(shell, words, { ...options, env: { ...ENV, ...env } });
}
const shells = windows ? ["powershell", "pwsh"] : ["bash"];
const kits = path.join(data, "kits");

// 1. A broken archive is refused before anything is unpacked.
for (const shell of shells) {
  const r = await kit(["status"], { shell, env: { HORNHOOF_KIT_URL: `${SITE}/broken.zip` } });
  const left = fs.existsSync(kits) ? fs.readdirSync(kits) : [];
  point(`${shell}: a broken archive is refused`, r.code !== 0 && /SHA-256 mismatch|checksum/i.test(r.text) && left.length === 0, `${r.code} ${left} ${r.text}`);
}

// Folders a killed run left: the old one goes, one of a live run stays.
const suffix = windows ? 32 : 6;
const stale = path.join(kits, `.tmp.${"a".repeat(suffix)}`);
const live = path.join(kits, `.tmp.${"b".repeat(suffix)}`);
fs.mkdirSync(stale, { recursive: true });
fs.mkdirSync(live);
const twoHoursAgo = new Date(Date.now() - 7_200_000);
fs.utimesSync(stale, twoHoursAgo, twoHoursAgo);

// 2. Docker that is slow to start, or not there.
let relay;
const relayOn = () => (relay = spawn(process.env.RELAY, [], { stdio: "inherit" }));
const relayOff = () => relay?.kill();
if (windows) {
  const engine = await kit(["status"]);
  point("Windows containers: the installer says to switch to Linux containers", engine.code !== 0 && /Switch to Linux containers/.test(engine.text), engine.text);
  await run("powershell", ["-NoProfile", "-Command", "Stop-Service -Force docker"]);
}
let late = false;
const install = await kit(["install", "50", "50", "10"], {
  watch: windows ? (text, stdin) => {
    if (!late && /Still waiting for Docker/.test(text)) {
      late = true;
      relayOn();
    }
    stdin.end();
  } : undefined,
  timeout: 420_000,
});
if (windows) {
  point("a slow Docker: the installer says it waits, then goes on", late && /Waiting for Docker to start/.test(install.text), install.text);
  if (!late) relayOn();
}
const installed = point("install", install.code === 0, install.text);
point("the old .tmp. folder is gone, the fresh one stays", !fs.existsSync(stale) && fs.existsSync(live));
fs.rmSync(live, { recursive: true, force: true });

/** Everything that needs the installed ship. */
async function walk() {
  const health = async () => {
    const address = /http:\/\/127\.0\.0\.1:(\d+)/.exec((await kit(["status"])).text);
    if (!address) return false;
    return (await fetch(`${address[0]}/api/health`).catch(() => undefined))?.status === 200;
  };
  if (!point("status: the ship answers on this computer", await health())) return;
  const second = await kit(["list"], { shell: shells.at(-1) });
  point("a second run takes the installed kit; list names the ship", second.code === 0 && /already installed/.test(second.text) && /keel/.test(second.text), second.text);

  let r = await kit(["stop"]);
  point("stop", r.code === 0 && /stopped/i.test((await kit(["status"])).text), r.text);
  r = await kit(["start"]);
  point("start", r.code === 0 && (await health()), r.text);
  r = await kit(["restart"]);
  point("restart", r.code === 0 && (await health()), r.text);

  const marker = () => out(["exec", "hornhoof-keel", "cat", "/data/walk-marker"]);
  const mark = (word) => docker(["exec", "-i", "hornhoof-keel", "sh", "-c", "cat > /data/walk-marker"], { input: word });
  await mark("before");
  point("docker exec -i takes an input to its end", (await marker()) === "before", await marker());
  const saved = path.join(dir, "saved");
  r = await kit(["backup", saved]);
  point("backup", r.code === 0 && fs.existsSync(saved) && fs.readdirSync(saved).length > 0, r.text);
  await mark("after");
  r = await kit(["restore", saved]);
  point("restore brings back what the backup held", r.code === 0 && (await marker()) === "before", r.text);

  r = await kit(["doctor", "--once"]);
  point("doctor", r.code === 0 && /Docker ready/.test(r.text), r.text);
  if (windows) {
    relayOff();
    let again = false;
    r = await kit(["doctor"], {
      watch: (text, stdin) => {
        if (again || !/Press Enter to check Docker again/.test(text)) return;
        again = true;
        relayOn();
        setTimeout(() => stdin.end("\n"), 3000);
      },
      timeout: 90_000,
    });
    point("without Docker: the instruction, then the retry", again && /WSL 2/.test(r.text) && /Docker ready/.test(r.text), r.text);
    if (!again) relayOn();
    await sleep(2000);
  }

  // 3. The join line of the ship's card. The ship is a container of the same image with its door of computers
  // published on the address the computer's Docker reaches, as the launcher publishes it.
  const image = await out(["inspect", "-f", "{{.Image}}", "hornhoof-keel"]);
  const address = windows
    ? (await run("wsl", ["-d", process.env.WSL, "--", "hostname", "-I"])).text.trim().split(/\s+/)[0]
    : (await run("colima", ["ssh", "--", "hostname", "-I"])).text.trim().split(/\s+/)[0];
  r = await docker(["run", "-d", "--name", "walk-ship", "--memory", "1g", "--read-only", "--init", "--pids-limit", "4096",
    "--tmpfs", "/tmp:rw,exec,nosuid,nodev,size=256m", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--user", "65532:65532",
    "-v", "walk-ship-data:/data", "-v", "walk-ship-private:/var/lib/hornhoof-private", "-p", `${address}:7443:7443`,
    "-e", "HORNHOOF_FRPC_PATH=", "-e", "HORNHOOF_INSTANCE=walk-ship", "-e", "HORNHOOF_MACHINE_NAME=walk-ship",
    "-e", `HORNHOOF_DOOR_ADDR=${address}`, "-e", "HORNHOOF_DOOR_PORT=7443", image]);
  const inShip = (file, ...words) => docker(["exec", "-i", "walk-ship", "node", "--input-type=module", "-", ...words], {
    input: fs.readFileSync(path.join(here, "../walks", file)),
  });
  const api = async (...words) => (await inShip("api.mjs", ...words)).text.trim();
  for (let i = 0; i < 90 && (await docker(["exec", "walk-ship", "node", "-e", 'fetch("http://127.0.0.1:8080/").then(()=>process.exit(0),()=>process.exit(1))'])).code !== 0; i += 1) await sleep(1000);
  await api("POST", "/api/shared/membership/setup", '{"name":"Stand","email":"stand@example.com"}');
  const door = await api("POST", "/api/shared/machines/fleet/door", JSON.stringify({ enabled: true, bind: address, cidr: "172.16.0.0/12", port: 7443 }));
  const made = (await inShip("join.mjs")).text.trim();
  if (!point("the ship gives a join line", door.startsWith("200") && made.startsWith("{"), `${door}\n${made}`)) return;
  const { origin, server, code, fingerprint } = JSON.parse(made);
  const line = installerLine(SITE, ["join", origin, server, code, fingerprint, 50, 50], windows);
  const node = `node-${String(server).slice(0, 16)}`;
  r = windows
    // As a person's own Windows PowerShell has it; every other run here has PowerShell 7 above it.
    ? await run("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", line], { env: Object.fromEntries(Object.entries(ENV).filter(([key]) => key.toLowerCase() !== "psmodulepath")) })
    : await run("bash", ["-c", line], { env: ENV });
  const fleet = async () => JSON.parse((await api("GET", "/api/shared/machines")).replace(/^200 /, "") || "{}").machines ?? [];
  await sleep(5000);
  const machines = await fleet().catch(() => []);
  if (!point("the card's line joins this computer", r.code === 0 && machines.length === 1 && machines[0].online, `${r.code} ${JSON.stringify(machines)} ${r.text}`)) return;

  // 4. The clearing after a disconnect: the entry of the schedule, run by the computer's own scheduler.
  const label = `app.hornhoof.hornhoof-${node}.tidy`;
  if (windows) {
    r = await run("schtasks", ["/query", "/tn", label, "/xml"]);
    point("the scheduled task is there, every 5 minutes", r.code === 0 && /<Interval>PT5M</.test(r.text) && /conhost\.exe/.test(r.text), r.text);
    point("the task runs on battery and has no time limit",
      /<DisallowStartIfOnBatteries>false</.test(r.text) && /<StopIfGoingOnBatteries>false</.test(r.text) && /<ExecutionTimeLimit>PT0S</.test(r.text), r.text);
  } else {
    r = await run("launchctl", ["print", `gui/${process.getuid()}/${label}`]);
    point("the launchd agent is there, every 5 minutes", r.code === 0 && /run interval = 300 seconds/.test(r.text), r.text);
  }
  const start = () => windows
    ? run("schtasks", ["/run", "/tn", label])
    : run("launchctl", ["kickstart", `gui/${process.getuid()}/${label}`]);
  const nodeContainer = `hornhoof-${node}`;
  r = await kit(["backup"], { env: { HORNHOOF_INSTANCE: node } });
  const backups = path.join(data, "backups", nodeContainer);
  point("the joined computer has a backup", r.code === 0 && fs.existsSync(backups), r.text);
  await start();
  await sleep(20_000);
  point("a run before the disconnect takes nothing", (await out(["ps", "-q", "--filter", `name=^${nodeContainer}$`])) !== "");

  await api("POST", "/api/shared/machines/fleet/revoke", JSON.stringify({ machine: machines[0].id }));
  let gone = false;
  for (let i = 0; i < 60 && !gone; i += 1) {
    await sleep(2000);
    gone = (await docker(["exec", nodeContainer, "/app/app-server", "machines", "gone"])).code === 0;
  }
  if (!point("the computer learns it was disconnected", gone)) return;
  await docker(["rm", "-f", "walk-ship"]);
  await docker(["volume", "rm", "walk-ship-data", "walk-ship-private"]);
  r = await kit(["remove", "--delete-data", "--confirm", "keel"]);
  point("remove --delete-data takes the first ship and leaves the joined computer",
    r.code === 0 && (await out(["ps", "-a", "--format", "{{.Names}}"])) === nodeContainer && !(await out(["volume", "ls", "-q"])).includes("keel"), r.text);
  await start();
  const left = async () => ({
    containers: await out(["ps", "-a", "-q"]),
    volumes: await out(["volume", "ls", "-q"]),
    networks: await out(["network", "ls", "-q", "--filter", "name=hornhoof"]),
    images: await out(["image", "ls", "-q", "hornhoof-trading"]),
    backups: fs.existsSync(backups),
    folder: fs.existsSync(path.join(data, `tidy-${nodeContainer}`)),
    entry: (await (windows ? run("schtasks", ["/query", "/tn", label]) : run("launchctl", ["print", `gui/${process.getuid()}/${label}`]))).code === 0,
  });
  let rest;
  for (let i = 0; i < 12; i += 1) {
    await sleep(10_000);
    rest = await left();
    if (!Object.values(rest).some(Boolean)) break;
  }
  if (!point("the scheduled run takes container, volumes, network, images, backups and itself", !Object.values(rest).some(Boolean), JSON.stringify(rest))) {
    if (windows) await run("schtasks", ["/query", "/tn", label, "/v", "/fo", "list"]);
    // What the scheduler would have run, by hand: tells the task apart from the clearing.
    const copy = path.join(data, `tidy-${nodeContainer}`, windows ? "hornhoof-launcher.exe" : "hornhoof-launcher");
    if (fs.existsSync(copy)) await run(copy, ["tidy", nodeContainer]);
  }

  // The last installation takes the downloaded kit with it.
  r = await kit(["remove", "--delete-data", "--confirm", "keel"]);
  point("with nothing installed the kit goes too", r.code === 0 && !fs.existsSync(kits), `${r.text} ${fs.existsSync(kits) ? fs.readdirSync(kits) : ""}`);
}
if (installed) await walk();

relayOff();
site.close();
console.log(failed ? `${failed} FAILED` : "ALL PASSED");
process.exit(failed ? 1 : 0);
