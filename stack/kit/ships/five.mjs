// Five ships on one computer (the long run). Usage: node five.mjs CHANNEL [NEWER_CHANNEL]; SHIPS_IO is where the
// figures go. Every point ends with one line in report.json; a point that fails does not stop the next.
import fs from "node:fs";
import path from "node:path";
import { AGENTS, address, container, docker, drain, drive, installer, io, letter, note, notes, seed, session, sh, startModel, unanswered, unpack, wait } from "./stand.mjs";

const [channel, newer] = process.argv.slice(2);
const ships = [1, 2, 3, 4, 5];
const report = [];
// What the plan does not allow; any of it ends the run with 1.
const bad = [];
const need = (what, ok) => ok || bad.push(what);
const ctl = (value) => fs.writeFileSync(path.join(io, "ctl.json"), JSON.stringify(value));
const tell = (point, record) => {
  report.push({ point, ...record });
  fs.writeFileSync(path.join(io, "report.json"), JSON.stringify(report, null, 1));
  console.log(point, JSON.stringify(record));
};

const exec = (i, command) => docker("exec", container(i), "sh", "-c", command).trim();
const kernelKills = () => { try { return sh("sudo", ["dmesg"]).split("\n").filter((l) => /Out of memory: Killed|oom-kill:/.test(l)); } catch { return ["dmesg is not readable"]; } };
const state = (i) => { try { return docker("inspect", "-f", "{{.State.Running}} restarts={{.RestartCount}} oom={{.State.OOMKilled}}", container(i)).trim(); } catch { return "gone"; } };
const lines = (i) => +exec(i, "ps -eo args= | grep -c '[o]pencode serve' || true");

let watching = ships;
const pages = [];
async function watch() {
  while (watching.length) {
    for (const i of watching) {
      const t = Date.now();
      let ms = -1;
      try { if ((await (await session(i))("GET", "/api/project")).status === 200) ms = Date.now() - t; } catch { /* Counted as no answer. */ }
      pages.push({ t, ship: i, ms });
      note("pages.jsonl", { ship: i, ms, memory: +/MemAvailable:\s+(\d+)/.exec(fs.readFileSync("/proc/meminfo", "utf8"))[1] >> 10 });
    }
    await wait(5);
  }
}
const slowest = (since, of) => Object.fromEntries(of.map((i) => {
  const own = pages.filter((p) => p.t >= since && p.ship === i);
  return [i, { worst: Math.max(...own.map((p) => p.ms)), unanswered: own.filter((p) => p.ms < 0).length }];
}));
const twice = () => {
  const seen = new Map();
  for (const t of notes("turns.jsonl")) if (t.phase === "asked") seen.set(t.token, (seen.get(t.token) ?? 0) + 1);
  return [...seen.values()].filter((n) => n > 1).length;
};

// A file of work in each ship, to be found as it was after every point.
const sentinel = (i) => exec(i, "sha256sum /data/sentinel/work.bin | cut -d' ' -f1");
const sentinels = {};
const kept = (of) => of.filter((i) => sentinel(i) !== sentinels[i]);

let script = unpack(channel);
const installed = [];
for (const i of ships) installed.push(await installer(script, i, "install", "100", "100", "10"));
need("install", installed.every((r) => r.ok));
tell("install", { ok: installed.map((r) => r.ok), failed: installed.filter((r) => !r.ok).map((r) => r.text.slice(-1500)) });
ctl({});
startModel(ships);
for (const i of ships) {
  await seed(i);
  exec(i, "mkdir -p /data/sentinel && head -c 1000000 /dev/urandom > /data/sentinel/work.bin");
  sentinels[i] = sentinel(i);
}
const watched = watch();

// `steady`: nothing is restarted, so every page answers within two seconds.
async function point(title, work, steady = true) {
  const since = Date.now();
  try {
    const record = await work(since);
    const [own, lost] = [slowest(since, watching), kept(watching)];
    need(`${title}: a page`, !steady || Object.values(own).every((p) => !p.unanswered && p.worst <= 2000));
    need(`${title}: a file`, !lost.length);
    need(`${title}: killed for memory`, !record.kills?.length);
    need(`${title}: an installer`, ![record.ok].flat().includes(false) && record.removed !== false && !record.left?.filter(Boolean).length);
    tell(title, { ...record, pages: own, ships: ships.map(state), lostSentinels: lost });
  } catch (error) {
    need(`${title}: broke`, false);
    tell(title, { broke: String(error.stack ?? error).slice(0, 1000) });
  }
}

// What a line at rest costs besides memory: two ships with six lines each, the other three with none.
const PROCS = `const fs=require("fs"),out={};for(const p of fs.readdirSync("/proc").filter(Number)){if(+p===process.pid)continue;try{const s=fs.readFileSync("/proc/"+p+"/stat","utf8"),end=s.lastIndexOf(")"),f=s.slice(end+2).split(" ");out[p]=[s.slice(s.indexOf("(")+1,end),+f[11]+ +f[12]]}catch{}}console.log(JSON.stringify(out))`;
const processes = (i) => JSON.parse(docker("exec", container(i), "node", "-e", PROCS));
/** Per program: how many, and the percent of one processor it used over `seconds` (100 ticks a second). */
const used = (before, after, seconds) => {
  const all = {};
  for (const [pid, [program, ticks]] of Object.entries(after)) {
    const one = (all[program] ??= { count: 0, percent: 0 });
    one.count += 1;
    one.percent = +(one.percent + (ticks - (before[pid]?.[1] ?? 0)) / seconds).toFixed(2);
  }
  return all;
};

await point("0 lines at rest", async () => {
  ctl({});
  for (const i of [1, 2]) for (const agent of AGENTS) await letter(i, agent);
  const drained = await drain([1, 2], 420);
  await wait(60);
  const before = ships.map(processes);
  await wait(300);
  return { drained, rest: Object.fromEntries(ships.map((i, n) => [i, { lines: lines(i), programs: used(before[n], processes(i), 300) }])) };
});

await point("1-2 all at work, more than the memory holds", async () => {
  ctl({ hog: 900, hold: 30 });
  const before = kernelKills().length;
  await drive(ships, 420, 3);
  const drained = await drain(ships, 600);
  return { sent: notes("sent.jsonl").length, drained, paidTwice: twice(), kills: kernelKills().slice(before) };
});

await point("3 idle lines beside a ship that waits", async () => {
  ctl({});
  for (const i of [1, 2, 3, 4]) for (const agent of AGENTS) await letter(i, agent);
  await drain([1, 2, 3, 4], 300);
  const idle = [1, 2, 3, 4].map(lines);
  ctl({ hog: 900, hold: 30 });
  for (const agent of AGENTS) await letter(5, agent);
  const drained = await drain([5], 420);
  return { idleBefore: idle, idleAfter: [1, 2, 3, 4].map(lines), drained };
});

await point("4 a disk smaller than the five shares", async () => {
  ctl({ bytes: 5_000_000 });
  const free = +sh("df", ["--output=avail", "-B1", "/var/lib/docker"]).split("\n")[1];
  const filler = "/var/tmp/longrun-filler";
  sh("sudo", ["fallocate", "-l", String(Math.max(0, free - 600_000_000)), filler]);
  try {
    await wait(90);
    await drive(ships, 180, 6);
    const drained = await drain(ships, 300);
    const said = [...new Set(notes("turns.jsonl").map((t) => t.full).filter(Boolean))];
    return { drained, said: said.slice(0, 6) };
  } finally {
    sh("sudo", ["rm", "-f", filler]);
  }
});

await point("5 one under load, four quiet", async (since) => {
  ctl({ hog: 900, hold: 60 });
  const loaded = drive([1], 240, 2);
  await wait(60);
  const quiet = [];
  for (const i of [2, 3, 4, 5]) {
    const t = Date.now();
    await letter(i, "a01");
    await drain([i], 120);
    quiet.push({ ship: i, seconds: (Date.now() - t) / 1000 });
  }
  await loaded;
  return { quiet, pagesUnderLoad: slowest(since, [2, 3, 4, 5]), drained: await drain([1], 420) };
});

await point("6 Docker starts anew", async () => {
  ctl({});
  const before = ships.map(address);
  for (const i of ships) await letter(i, "a01");
  sh("sudo", ["systemctl", "restart", "docker"]);
  await wait(60);
  const after = ships.map(address);
  for (const i of ships) await letter(i, "a02");
  const drained = await drain(ships, 300);
  return { before, after, drained, lost: ships.flatMap((i) => unanswered(i).map((s) => s.token)) };
}, false);

await point("7 all take a new version at once", async () => {
  if (!newer) return { skipped: "no newer kit" };
  // A ship that took the newer kit removes the older one, so what follows goes by the newer installer.
  script = unpack(newer);
  const taken = await Promise.all(ships.map((i) => installer(script, i, "install", "100", "100", "10")));
  await wait(30);
  for (const i of ships) await letter(i, "a03");
  const drained = await drain(ships, 300);
  const images = docker("images", "--format", "{{.Repository}}:{{.Tag}} {{.Size}}", "hornhoof-trading").trim().split("\n");
  return { ok: taken.map((r) => r.ok), failed: taken.filter((r) => !r.ok).map((r) => r.text.slice(-1500)), images, containers: ships.map((i) => docker("inspect", "-f", "{{.Image}}", container(i)).trim().slice(0, 19)), drained };
}, false);

await point("9 one ship is removed with its data", async () => {
  watching = [1, 2, 3, 4];
  const removed = await installer(script, 5, "remove", "--delete-data", "--confirm", "longrun-5");
  for (const i of watching) await letter(i, "a04");
  const drained = await drain(watching, 300);
  return { removed: removed.ok, said: removed.text.slice(-600), left: docker("volume", "ls", "-q").split("\n").filter((v) => v.includes("longrun-5")), drained };
});

watching = [];
await watched;
for (const i of [1, 2, 3, 4]) fs.writeFileSync(path.join(io, `ship-${i}.log`), sh("sh", ["-c", `docker logs -t ${container(i)} 2>&1 | tail -2000`]));
fs.writeFileSync(path.join(io, "kernel.log"), kernelKills().join("\n"));
const refused = notes("sent.jsonl").filter((s) => !(s.status > 0 && s.status < 300));
const lost = ships.flatMap((i) => unanswered(i).map((s) => s.token));
need("a letter was refused", !refused.length);
need("a letter is unanswered", !lost.length);
need("a turn was paid twice", !twice());
tell("verdict", { bad, refused: refused.length, unanswered: lost.length, paidTwice: twice() });
process.exit(bad.length ? 1 : 0);
