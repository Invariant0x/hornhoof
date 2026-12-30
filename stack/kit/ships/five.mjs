// Five ships on one computer (the long run). Usage: node five.mjs CHANNEL [NEWER_CHANNEL]; SHIPS_IO is where the
// figures go. Every point ends with one line in report.json; a point that fails does not stop the next.
import fs from "node:fs";
import path from "node:path";
import { address, container, docker, drain, drive, installer, io, letter, refused, seed, sent, session, sh, startModel, unanswered, unpack, wait } from "./stand.mjs";

const [channel, newer] = process.argv.slice(2);
const ships = [1, 2, 3, 4, 5];
const report = [];
// What the plan does not allow; any of it ends the run with 1.
const bad = [];
const need = (what, ok) => ok || bad.push(what);
const tell = (point, record) => {
  report.push({ point, ...record });
  fs.writeFileSync(path.join(io, "report.json"), JSON.stringify(report, null, 1));
  console.log(point, JSON.stringify(record));
};

const exec = (i, command) => docker("exec", container(i), "sh", "-c", command).trim();
// The journal keeps every line with its time of day; the ring `dmesg` reads keeps only the last of the long reports.
const kernelKills = () => { try { return sh("sudo", ["journalctl", "-k", "-b", "-o", "short-precise", "--no-pager"]).split("\n").filter((l) => /out of memory: Killed/i.test(l)); } catch { return ["the kernel's journal is not readable"]; } };
const state = (i) => { try { return docker("inspect", "-f", "{{.State.Running}} restarts={{.RestartCount}} oom={{.State.OOMKilled}}", container(i)).trim(); } catch { return "gone"; } };
/** What each ship costs the computer now: its memory and processor. */
const costs = () => docker("stats", "--no-stream", "--format", "{{.Name}} {{.MemUsage}} {{.CPUPerc}}").trim().split("\n").sort();
const available = () => +/MemAvailable:\s+(\d+)/.exec(fs.readFileSync("/proc/meminfo", "utf8"))[1] >> 10;

let watching = ships;
const pages = [];
async function watch() {
  while (watching.length) {
    for (const i of watching) {
      let t = Date.now();
      let ms = -1;
      try {
        const call = await session(i);
        t = Date.now();
        const [project, chat] = [await call("GET", "/api/project"), await call("GET", "/api/shared/inbox/summary")];
        if (project.status === 200 && chat.status === 200) ms = Date.now() - t;
      } catch { /* Counted as no answer. */ }
      pages.push({ t, ship: i, ms, memory: available() });
    }
    await wait(5);
  }
}
const slowest = (since, of) => Object.fromEntries(of.map((i) => {
  const own = pages.filter((p) => p.t >= since && p.ship === i);
  return [i, { worst: Math.max(...own.map((p) => p.ms)), unanswered: own.filter((p) => p.ms < 0).length }];
}));
// A file of work in each ship, to be found as it was after every point.
const sentinel = (i) => exec(i, "sha256sum /data/sentinel/work.bin | cut -d' ' -f1");
const sentinels = {};
const kept = (of) => of.filter((i) => sentinel(i) !== sentinels[i]);

let script = unpack(channel);
const installed = [];
for (const i of ships) installed.push(await installer(script, i, "install", "100", "100", "10"));
need("install", installed.every((r) => r.ok));
tell("install", { ok: installed.map((r) => r.ok), failed: installed.filter((r) => !r.ok).map((r) => r.text.slice(-1500)) });
startModel(ships);
for (const i of ships) {
  await seed(i);
  exec(i, "mkdir -p /data/sentinel && head -c 1000000 /dev/urandom > /data/sentinel/work.bin");
  sentinels[i] = sentinel(i);
}
const watched = watch();

// `steady`: nothing is restarted, so every page answers within two seconds.
async function point(title, work, steady = true) {
  const [since, killed] = [Date.now(), kernelKills().length];
  try {
    const record = await work(since);
    const [own, lost, kills] = [slowest(since, watching), kept(watching), kernelKills().slice(killed)];
    need(`${title}: a page`, !steady || Object.values(own).every((p) => !p.unanswered && p.worst <= 2000));
    need(`${title}: a file`, !lost.length);
    need(`${title}: killed for memory`, !kills.length);
    need(`${title}: an installer`, ![record.ok].flat().includes(false) && record.removed !== false && !record.left?.filter(Boolean).length);
    const lowestMB = Math.min(...pages.filter((p) => p.t >= since).map((p) => p.memory));
    tell(title, { ...record, costs: costs(), lowestMB, kills, pages: own, ships: ships.map(state), lostSentinels: lost });
  } catch (error) {
    need(`${title}: broke`, false);
    tell(title, { broke: String(error.stack ?? error).slice(0, 1000) });
  }
}

await point("1 all write at once", async () => {
  const before = sent.length;
  await drive(ships, 180, 1);
  return { sent: sent.length - before, drained: await drain(ships, 600) };
});

await point("2 at rest", async () => {
  await wait(120);
  return {};
});

await point("3 a disk smaller than the five shares", async () => {
  // 1 GB of work in each ship, which nothing removes: with the disk almost full every ship is over its level.
  for (const i of ships) exec(i, "head -c 1000000000 /dev/urandom > /data/sentinel/weight.bin");
  const free = +sh("df", ["--output=avail", "-B1", "/var/lib/docker"]).split("\n")[1];
  const filler = "/var/tmp/longrun-filler";
  sh("sudo", ["fallocate", "-l", String(Math.max(0, free - 150_000_000)), filler]);
  try {
    await wait(90);
    await drive(ships, 180, 6);
    const drained = await drain(ships, 300);
    const used = ships.map((i) => +exec(i, "du -sbc /data /var/lib/hornhoof-private 2>/dev/null | tail -1 | cut -f1"));
    const left = +sh("df", ["--output=avail", "-B1", "/var/lib/docker"]).split("\n")[1];
    return { drained, used, leftOnDisk: left };
  } finally {
    sh("sudo", ["rm", "-f", filler]);
    for (const i of ships) exec(i, "rm -f /data/sentinel/weight.bin");
  }
});

await point("4 Docker starts anew", async () => {
  const before = ships.map(address);
  for (const i of ships) await letter(i, "a01");
  sh("sudo", ["systemctl", "restart", "docker"]);
  await wait(60);
  const after = ships.map(address);
  for (const i of ships) await letter(i, "a02");
  const drained = await drain(ships, 300);
  return { before, after, drained };
}, false);

await point("5 all take a new version at once", async () => {
  if (!newer) return { skipped: "no newer kit" };
  // A ship that took the newer kit removes the older one, so what follows goes by the newer installer.
  script = unpack(newer);
  const taken = await Promise.all(ships.map((i) => installer(script, i, "install", "100", "100", "10")));
  await wait(30);
  for (const i of ships) await letter(i, "a03");
  const drained = await drain(ships, 300);
  const images = docker("images", "--format", "{{.Repository}}:{{.Tag}} {{.Size}}", "hornhoof-trading").trim().split("\n");
  // The last ship to leave the older image removes it.
  need("5: the replaced image stays on the disk", images.length === 1);
  return { ok: taken.map((r) => r.ok), failed: taken.filter((r) => !r.ok).map((r) => r.text.slice(-1500)), images, containers: ships.map((i) => docker("inspect", "-f", "{{.Image}}", container(i)).trim().slice(0, 19)), drained };
}, false);

await point("6 one ship is removed with its data", async () => {
  watching = [1, 2, 3, 4];
  // The stand's own model is on the ship's network, which a person's computer has nothing like.
  docker("network", "disconnect", `${container(5)}-network`, "hornhoof-longrun-model");
  const removed = await installer(script, 5, "remove", "--delete-data", "--confirm", "longrun-5");
  for (const i of watching) await letter(i, "a04");
  const drained = await drain(watching, 300);
  return { removed: removed.ok, said: removed.text.slice(-600), left: docker("volume", "ls", "-q").split("\n").filter((v) => v.includes("longrun-5")), drained };
});

watching = [];
await watched;
for (const i of [1, 2, 3, 4]) fs.writeFileSync(path.join(io, `ship-${i}.log`), sh("sh", ["-c", `docker logs -t ${container(i)} 2>&1 | tail -2000`]));
fs.writeFileSync(path.join(io, "kernel.log"), kernelKills().join("\n"));
const lost = [];
for (const i of [1, 2, 3, 4]) lost.push(...(await unanswered(i)));
need("a letter was refused", !refused().length);
need("a letter is unanswered", !lost.length);
tell("verdict", { bad, sent: sent.length, refused: refused().slice(0, 10), unanswered: lost.length });
process.exit(bad.length ? 1 : 0);
