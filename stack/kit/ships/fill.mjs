// The fill proof: one ship made by the installer with a small share of the disk, filled again and again with
// what agents leave behind while turns go on. Usage: node fill.mjs CHANNEL GB. Figures: SHIPS_IO/fill-GB.json.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { container, docker, installer, io, letter, notes, seed, sh, startModel, unpack, wait } from "./stand.mjs";

const [channel, gb] = [process.argv[2], +process.argv[3]];
const quota = gb * 1024 ** 3;
const report = { gb, phases: [], events: [], installs: [], lost: [] };
const save = () => fs.writeFileSync(path.join(io, `fill-${gb}.json`), JSON.stringify(report, null, 1));

const script = unpack(channel);
const made = await installer(script, 1, "install", "100", "100", String(gb));
if (!made.ok) throw new Error(made.text.slice(-2000));
const ship = container(1);
fs.writeFileSync(path.join(io, "ctl.json"), "{}");
startModel([1]);
await seed(1);

// Turns go on for as long as the proof does.
let going = true;
const turns = (async () => {
  for (let n = 0; going; n++) {
    await letter(1, `a0${(n % 4) + 1}`);
    await wait(5);
  }
})();

const planted = fs.readFileSync(path.join(import.meta.dirname, "plant.cjs"));
const inShip = (name, args) => ["exec", "-i", ship, "node", "-", name, JSON.stringify(args)];
const plant = (name, args = {}) => JSON.parse(sh("docker", inShip(name, args), { input: planted }).trim().split("\n").at(-1));
const exists = (folder) => docker("exec", ship, "sh", "-c", `test -d '${folder}' && echo y || true`).trim() === "y";
const used = () => +docker("exec", ship, "sh", "-c", "du -sb --total /data /var/lib/hornhoof-private 2>/dev/null | tail -1 | cut -f1");
let candidates = [];
let work = {};
let watcher;
function watch() {
  watcher?.kill();
  watcher = spawn("docker", inShip("watch", { candidates: candidates.map((c) => c.at) }));
  watcher.stdin.end(planted);
  let rest = "";
  watcher.stdout.on("data", (data) => {
    const all = (rest + data).split("\n");
    rest = all.pop();
    for (const line of all.filter(Boolean)) {
      const event = JSON.parse(line);
      report.events.push({ ...event, hours: candidates.find((c) => c.at === event.at)?.hours });
    }
  });
}
const hashes = () => plant("hash", { candidates: candidates.map((c) => c.at) });
const remember = () => { work = { ...hashes(), ...work }; };
function check(phase) {
  const now = hashes();
  for (const [file, sum] of Object.entries(work)) if (now[file] !== sum) report.lost.push({ phase, file, now: now[file] ?? "gone" });
}
// Waits until the ship is below its level (85 %) or the time is up.
async function settle(name, seconds) {
  const start = Date.now();
  const before = used();
  let after = before;
  while (Date.now() - start < seconds * 1000) {
    await wait(10);
    after = used();
    if (after <= quota * 0.85) break;
  }
  check(name);
  report.phases.push({ name, start, end: Date.now(), usedBefore: before, usedAfter: after, share: +(after / quota).toFixed(3) });
  save();
  console.log(name, (before / quota).toFixed(2), "->", (after / quota).toFixed(2));
}

// 1. A full disk of things that can be fetched again, one copy in use, and /tmp to the brim.
candidates = [...plant("npm", { bytes: Math.round(quota * 0.03) }), ...plant("wave", { quota, tag: "w1" }), ...plant("clients"), ...plant("tmp")];
plant("work", { tag: "w1", bytes: Math.round(quota * 0.12) });
remember();
watch();
report.inUse = "/data/fill/w1/copy0";
docker("exec", "-d", ship, "sh", "-c", `cd '${report.inUse}' && exec sleep 3600`);
plant("brim");
await settle("1 full disk, full /tmp", 150);
plant("unbrim");
// 2. The agent installs what was removed; then more is fetched.
const installed = candidates[0].at;
for (let round = 0; round < 2; round++) {
  if (!exists(installed)) report.installs.push({ t: Date.now(), ...plant("ci") });
  candidates.push(...plant("wave", { quota, tag: `w2-${round}`, share: 0.2 }));
  remember();
  watch();
  plant("brim");
  await settle(`2.${round} installed again, filled again`, 150);
  plant("unbrim");
  await wait(70);
}
// 3. Work alone over the level (12 % of it is there already): everything that can be fetched goes, and the letter
// says so. The quota refuses no write, so the whole of it can be planted beside what is still there.
plant("work", { tag: "w3", bytes: Math.round(quota * 0.78) });
remember();
plant("brim");
await settle("3 only work left", 150);
await wait(200);
check("3 end");
going = false;
await turns;
await wait(60);
watcher.kill();

const answered = notes("turns.jsonl").filter((t) => t.phase === "answered");
const sent = notes("sent.jsonl");
for (const p of report.phases) p.turnsAnswered = answered.filter((t) => t.t >= p.start && t.t < p.end).length;
const seen = new Set(answered.map((t) => t.token));
report.turns = answered.length;
report.refusedSends = sent.filter((s) => !(s.status > 0 && s.status < 300));
report.unanswered = sent.filter((s) => s.status > 0 && s.status < 300 && !seen.has(s.token)).map((s) => s.token);
report.letterLine = [...new Set(notes("turns.jsonl").map((t) => t.full).filter(Boolean))];
report.workFiles = Object.keys(work).length;
report.stillThere = candidates.filter((c) => exists(c.at)).map((c) => c.at);
const asked = notes("turns.jsonl").filter((t) => t.phase === "asked").map((t) => t.token);
report.paidTwice = asked.length - new Set(asked).size;
report.storageLog = sh("sh", ["-c", `docker logs -t ${ship} 2>&1`]).split("\n").filter((l) => /Storage|removed the copy|panic/.test(l));
save();
console.log(JSON.stringify({ turns: report.turns, unanswered: report.unanswered.length, lost: report.lost.length, workFiles: report.workFiles, installs: report.installs.length, letterLine: report.letterLine }));
const bad = report.lost.length || report.unanswered.length || report.refusedSends.length || report.paidTwice || !report.turns || !report.letterLine.length;
process.exit(bad ? 1 : 0);
