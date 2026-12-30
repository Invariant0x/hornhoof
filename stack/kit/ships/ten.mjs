// The load of ten ships on one computer: a ladder of 1, 3, 5 and 10 (CI takes each step on a machine of its own), twenty
// agents on each ship, the even ships with the game
// mode off. Usage: node ten.mjs CHANNEL; SHIPS_IO is where report.json and table.md go. A step that breaks is a result:
// what broke first is written down. The agents' programs here are OpenCode (the only client of a stand-in model), not
// Claude Code. `node ten.mjs compare A/report.json B/report.json` lays two runs side by side. TEN_STEPS, TEN_AGENTS, TEN_WORK, TEN_REST (seconds) and TEN_LIMITS (the installer's
// processor %, memory % and disk GB) make a small trial of it.
import fs from "node:fs";
import path from "node:path";
import { MODEL, answers, available, container, docker, installer, io, joinModel, kernelKills, letter, name, page, patch, probe, run, seed, sent, session, startModel, unpack, wait } from "./stand.mjs";

const [channel, ...files] = process.argv.slice(2);
const env = process.env;
const STEPS = (env.TEN_STEPS ?? "1,3,5,10").split(",").map(Number);
const IDS = Array.from({ length: +(env.TEN_AGENTS ?? 20) }, (_, n) => `a${String(n + 1).padStart(2, "0")}`);
const [WORK, REST] = [+(env.TEN_WORK ?? 600), +(env.TEN_REST ?? 660)];
const LIMITS = (env.TEN_LIMITS ?? "100 100 10").split(" ");
// No step begins after this many minutes.
const LAST_START = 65 * 60_000;

// Seconds between the letters of one agent; the next is not sent before the last is answered.
const PERIOD = { heavy: 240, middle: 90, light: 600 };
// Of twenty 2 heavy, 4 middle and 14 light, as the sizes of a real backlog of the crews were (19, 37 and 126 tasks);
// a smaller trial team keeps about the same shares.
const role = (agent) => ((n) => (n < 2 ? "heavy" : n < 6 ? "middle" : "light"))((IDS.indexOf(agent) * 20) / IDS.length);
const TESTS = `const { test } = require("node:test"); const { pbkdf2Sync } = require("node:crypto");
for (let n = 0; n < 30; n++) test("t" + n, () => { for (const end = Date.now() + 1000; Date.now() < end; ) pbkdf2Sync("a", "b", 2000, 64, "sha512"); });`;
const WORKS = {
  heavy: (token) => `sh set -e; d=$(mktemp -d); cd $d; git init -q; mkdir src; for n in $(seq 1 400); do head -c 6000 /dev/urandom | base64 > src/f$n.txt; done; git add -A; git -c user.name=a -c user.email=a@example.com commit -qm work; find src -type f -exec sha256sum {} + > sums; tar czf all.tar.gz src; cat > t.test.js <<'END'
${TESTS}
END
node --test t.test.js > tests.log; cd /; rm -rf $d; echo "done: ${token}"`,
  middle: (token) => `sh ls -la; git --version; echo "done: ${token}"`,
  light: (token) => `sh date; df -h /data; cat /proc/loadavg; echo "done: ${token}"`,
};

const gameOn = (i) => i % 2 === 1;
const started = Date.now();
const report = { limits: LIMITS.join(" "), agents: IDS.length, work: WORK, rest: REST, steps: [] };
const ships = [];
/** What is being measured now; `phase` is "work", "drain" or "rest". */
let step;
let phase;

const sum = (list) => list.reduce((a, b) => a + b, 0);
const at = (list, share) => (list.length ? [...list].sort((a, b) => a - b)[Math.min(list.length - 1, Math.floor(list.length * share))] : null);
const broke = (what) => {
  if (step.broke.some((b) => b.what === what)) return;
  step.broke.push({ what, phase, second: Math.round((Date.now() - step.since) / 1000) });
  console.log("BROKE", what);
};

let watching = true;
async function watchPages() {
  for (; watching; await wait(5)) {
    await Promise.all(ships.map(async (i) => {
      const [now, ms] = [step, await page(i)];
      now.pages.push({ ship: i, phase, ms });
    }));
  }
}

async function watchShips() {
  for (let n = 0; watching; n++, await wait(15)) {
    const now = step;
    await Promise.all(ships.map(async (i) => {
      try {
        const [ship, during] = [await probe(i), phase];
        now.samples.push({ ship: i, phase: during, ...ship });
        if (ship.oomKills) broke(`ship ${i}: killed for memory`);
      } catch (error) {
        broke(`ship ${i}: its memory could not be read: ${String(error.message).slice(0, 200)}`);
      }
    }));
    const free = available();
    now.available.push(free);
    if (free < 500) broke("less than 500 MB of memory free on the computer");
    if (n % 4 === 0) console.log(new Date().toISOString(), phase, "free", free, "MB", ships.map((i) => now.samples.findLast((s) => s.ship === i)).map((s) => s && `${s.memory}MB/${s.parts.programs.count}`).join(" "));
  }
}

/** Marks which letters of ship `i` are answered, when, and how often. */
async function collect(i, since) {
  const own = new Map(sent.filter((s) => s.ship === i && s.status === 201 && s.at >= since).map((s) => [s.token, s]));
  if (!own.size) return;
  try {
    const seen = {};
    // Back a little: the clock of the ship and of this driver need not be one.
    for (const one of await answers(i, since)) {
      const letterSent = own.get(one.token);
      if (!letterSent) continue;
      seen[one.token] = (seen[one.token] ?? 0) + 1;
      letterSent.answeredAt ??= one.at;
      letterSent.times = seen[one.token];
    }
  } catch { /* A ship that is away has answered nothing. */ }
}
const open = (s) => s.status === 201 && !s.answeredAt;

async function work(seconds) {
  const until = Date.now() + seconds * 1000;
  // The heavy and the middle begin within the first minute, which is the rush; a watcher looks in at any time of the
  // work, and they come one after another.
  const light = IDS.filter((agent) => role(agent) === "light");
  const first = (i, agent, n) => (role(agent) === "light" ? ((light.indexOf(agent) + (i - 1) / ships.length) / light.length) * seconds : (n * 7 + i) % Math.min(60, seconds));
  const agents = ships.flatMap((i) => IDS.map((agent, n) => ({ i, agent, due: Date.now() + first(i, agent, n) * 1000 })));
  const sending = [];
  for (let n = 0; Date.now() < until; n++, await wait(1)) {
    for (const one of agents) {
      if (Date.now() < one.due || one.busy || (one.last && open(one.last))) continue;
      one.due = Date.now() + PERIOD[role(one.agent)] * 1000;
      one.busy = true;
      sending.push(letter(one.i, one.agent, WORKS[role(one.agent)]).then((last) => { one.last = last; one.busy = false; }));
    }
    if (n % 5 === 4) await Promise.all(ships.map((i) => collect(i, step.since - 5000)));
  }
  await Promise.all(sending);
}

const inspect = async (i) => (await run("docker", ["inspect", "-f", "{{.RestartCount}} {{.State.Running}}", container(i)])).stdout.trim().split(" ");

function figures() {
  const letters = sent.filter((s) => s.at >= step.since - 5000);
  const seconds = (list) => list.filter((s) => s.answeredAt).map((s) => (s.answeredAt - s.at) / 1000);
  const latency = (list) => Object.fromEntries(Object.keys(PERIOD).map((r) => {
    const own = seconds(list.filter((s) => role(s.agent) === r));
    return [r, { answered: own.length, median: at(own, 0.5), of95: at(own, 0.95), worst: at(own, 1) }];
  }));
  const counts = (list) => ({ sent: list.length, refused: list.filter((s) => s.status !== 201).length, unanswered: list.filter(open).length, twice: list.filter((s) => s.times > 1).length });
  const pages = (list) => {
    const good = list.filter((p) => p.ms >= 0).map((p) => p.ms);
    return { asked: list.length, unanswered: list.length - good.length, median: at(good, 0.5), of95: at(good, 0.95), worst: at(good, 1) };
  };
  const phaseOf = (samples, name) => {
    const own = samples.filter((s) => s.phase === name);
    if (!own.length) return null;
    const last = own.at(-1);
    const top = (get) => Math.max(...own.map(get));
    return {
      // Of one processor: 100 is one busy the whole time.
      cpuPercent: own.length > 1 ? Math.round((last.cpu - own[0].cpu) / (last.t - own[0].t) / 10) : null,
      memoryPeakMB: top((s) => s.memory), memoryEndMB: last.memory, anonEndMB: last.anon, parts: last.parts,
      programsPeak: top((s) => s.parts.programs.count), programsPeakRssMB: top((s) => s.parts.programs.rss), programsPeakPssMB: top((s) => s.parts.programs.pss),
    };
  };
  const perShip = Object.fromEntries(ships.map((i) => {
    const samples = step.samples.filter((s) => s.ship === i);
    const rest = samples.filter((s) => s.phase === "rest");
    const ended = Math.max(...letters.filter((s) => s.ship === i && s.answeredAt).map((s) => s.answeredAt));
    const seen = new Set(samples.flatMap((s) => s.programs));
    const left = rest.at(-1)?.programs ?? [];
    return [i, {
      game: gameOn(i), work: phaseOf(samples, "work"), rest: phaseOf(samples, "rest"), dataMB: samples.at(-1)?.data,
      // Programs that were seen in this step and are gone at its end, and those that stay after the last answer.
      programs: { seen: seen.size, closed: [...seen].filter((pid) => !left.includes(pid)).length, stay: left.length, secondsAfterLastAnswer: Number.isFinite(ended) && rest.length ? Math.round((rest.at(-1).t - ended) / 1000) : null },
      pages: pages(step.pages.filter((p) => p.ship === i)), letters: counts(letters.filter((s) => s.ship === i)), latency: latency(letters.filter((s) => s.ship === i)),
    }];
  }));
  const all = Object.values(perShip);
  const total = (get) => Math.round(sum(all.map((s) => get(s) ?? 0)));
  // What the ship answered to a letter it did not take.
  const refusals = letters.filter((s) => s.status !== 201).map(({ ship, agent, status, why }) => ({ ship, agent, status, why }));
  const byGame = (on) => {
    const own = all.filter((s) => s.game === on && s.rest);
    const mean = (get) => (own.length ? Math.round(sum(own.map(get)) / own.length) : null);
    return { ships: own.length, cpuPercent: mean((s) => s.rest.cpuPercent ?? 0), memoryMB: mean((s) => s.rest.memoryEndMB), worldMB: mean((s) => s.rest.parts.world.rss), worlds: sum(own.map((s) => s.rest.parts.world.count)) };
  };
  return {
    work: { cpuPercent: total((s) => s.work?.cpuPercent), memoryPeakMB: total((s) => s.work?.memoryPeakMB), programs: total((s) => s.work?.programsPeak), programsRssMB: total((s) => s.work?.programsPeakRssMB), programsPssMB: total((s) => s.work?.programsPeakPssMB) },
    rest: { cpuPercent: total((s) => s.rest?.cpuPercent), memoryMB: total((s) => s.rest?.memoryEndMB), programs: total((s) => s.programs.stay), programsRssMB: total((s) => s.rest?.parts.programs.rss), serverMB: total((s) => s.rest?.parts.server.rss), coreMB: total((s) => s.rest?.parts.core.rss), worldMB: total((s) => s.rest?.parts.world.rss) },
    restByGame: { on: byGame(true), off: byGame(false) },
    pages: pages(step.pages), letters: counts(letters), refusals, latency: latency(letters),
    lowestAvailableMB: Math.min(...step.available), perShip,
  };
}

/** One table of the steps of one or more runs: step by step, the runs next to each other. */
function table(reports) {
  const letterOf = (n) => String.fromCharCode(65 + n);
  const spread = (l) => (l?.answered ? `${Math.round(l.median)}/${Math.round(l.of95)}/${Math.round(l.worst)}` : "-");
  const rows = [
    ["ships", (s) => s.ships],
    ["memory of the ships, peak MB", (s) => s.work.memoryPeakMB],
    ["memory of the ships at rest, MB", (s) => s.rest.memoryMB],
    ["agent programs, peak / stay at rest", (s) => `${s.work.programs} / ${s.rest.programs}`],
    ["their resident memory (shared counted once), peak MB", (s) => `${s.work.programsRssMB} (${s.work.programsPssMB})`],
    ["those that stay, seconds after their ship's last answer", (s) => Math.max(...Object.values(s.perShip).map((own) => own.programs.secondsAfterLastAnswer ?? 0))],
    ["server / core / world at rest, MB", (s) => `${s.rest.serverMB} / ${s.rest.coreMB} / ${s.rest.worldMB}`],
    ["processor work / rest, % of one", (s) => `${s.work.cpuPercent} / ${s.rest.cpuPercent}`],
    ["at rest per ship, game on: % / MB", (s) => `${s.restByGame.on.cpuPercent} / ${s.restByGame.on.memoryMB}`],
    ["at rest per ship, game off: % / MB", (s) => `${s.restByGame.off.cpuPercent ?? "-"} / ${s.restByGame.off.memoryMB ?? "-"}`],
    ["page ms, median / 95 / worst", (s) => `${s.pages.median} / ${s.pages.of95} / ${s.pages.worst}`],
    ["pages unanswered", (s) => `${s.pages.unanswered} of ${s.pages.asked}`],
    ["heavy answer s, median/95/worst", (s) => spread(s.latency.heavy)],
    ["middle answer s", (s) => spread(s.latency.middle)],
    ["light answer s", (s) => spread(s.latency.light)],
    ["letters sent / refused / not answered 4 min after the work / answered twice", (s) => `${s.letters.sent} / ${s.letters.refused} / ${s.letters.unanswered ?? s.letters.lost} / ${s.letters.twice}`],
    ["restarts / killed for memory", (s) => `${s.restarts} / ${s.kills}`],
    ["lowest free memory MB", (s) => s.lowestAvailableMB],
    ["free disk at the end, GB", (s) => s.freeDiskGB],
    ["broke first", (s) => (s.broke[0] ? `${s.broke[0].what} (${s.broke[0].phase}, ${s.broke[0].second} s)` : "nothing")],
  ];
  const columns = reports.flatMap((r, n) => r.steps.filter((s) => s.work).map((s) => ({ s, n, name: `${s.ships} ships${/^\d+ 100 /.test(r.limits) ? "" : ` at ${r.limits.split(" ")[1]}%`}${reports.length > 1 ? `, ${letterOf(n)}` : ""}` })));
  columns.sort((a, b) => a.s.ships - b.s.ships || a.n - b.n);
  const line = (cells) => `| ${cells.join(" | ")} |`;
  const runs = reports.map((r, n) => `${reports.length > 1 ? `${letterOf(n)}: ` : ""}Hornhoof ${r.version}, ${r.agents} agents a ship (OpenCode with a stand-in model), ${r.work} s of work a step, processor, memory and disk limits ${r.limits}.`);
  return [...runs, "", line(["", ...columns.map((c) => c.name)]), line(["---", ...columns.map(() => "---")]), ...rows.map(([name, get]) => line([name, ...columns.map((c) => get(c.s))]))].join("\n");
}

function write() {
  fs.writeFileSync(path.join(io, "report.json"), JSON.stringify(report, null, 1));
  const said = table([report]);
  fs.writeFileSync(path.join(io, "table.md"), said + "\n");
  return said;
}

if (channel === "compare") {
  console.log(table(files.map((file) => JSON.parse(fs.readFileSync(file, "utf8")))));
  process.exit(0);
}

const script = unpack(channel);
/** Every ship an installation was begun for. */
const made = [];
let leaving;
/** The only way out: the trial's own containers and volumes go with it, after a failure and Ctrl-C too. */
const leave = (code) => (leaving ??= (async () => {
  watching = false;
  try { docker("rm", "-f", MODEL); } catch { /* Never started. */ }
  for (const i of made) {
    const removed = await installer(script, i, "remove", "--delete-data", "--confirm", name(i));
    if (!removed.ok) console.log(`${name(i)} was not removed:`, removed.text.slice(-600));
  }
  process.exit(code);
})());
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => leave(1));
process.on("uncaughtException", (error) => { console.error(error); leave(1); });
report.version = /^HH_VERSION='?([\d.]+)/m.exec(fs.readFileSync(script, "utf8"))?.[1];
let watched;
for (const count of STEPS) {
  if (Date.now() - started > LAST_START) { report.skipped = `no time left for ${count} ships`; break; }
  const fresh = [];
  const record = { ships: count, since: Date.now(), broke: [], samples: [], pages: [], available: [] };
  step = record;
  phase = "install";
  const killed = kernelKills().length;
  for (let i = ships.length + 1; i <= count; i++) {
    try {
      if (leaving) break;
      made.push(i);
      const installed = await installer(script, i, "install", ...LIMITS);
      if (!installed.ok) throw new Error(installed.text.slice(-600));
      i === 1 ? startModel([1], "600m") : joinModel(i);
      await seed(i, IDS);
      if (!gameOn(i)) await patch(await session(i), "shared/crew", (old) => ({ ...old, gameMode: false }));
      fresh.push(i);
    } catch (error) {
      broke(`ship ${i} could not be set up: ${String(error.message).slice(0, 600)}`);
      break;
    }
  }
  ships.push(...fresh);
  if (!ships.length) { report.steps.push(record); break; }
  const before = await Promise.all(ships.map(inspect));
  record.installSeconds = Math.round((Date.now() - record.since) / 1000);
  record.since = Date.now();
  phase = "work";
  watched ??= Promise.all([watchPages(), watchShips()]);
  await work(WORK);
  phase = "drain";
  for (const end = Date.now() + 240_000; Date.now() < end && sent.some((s) => s.at >= record.since - 5000 && open(s)); await wait(5)) {
    await Promise.all(ships.map((i) => collect(i, record.since - 5000)));
  }
  phase = "rest";
  // A core that puts idle agents to sleep does so 5 to 10 minutes after their last letter.
  await wait(REST);
  await Promise.all(ships.map((i) => collect(i, record.since - 5000)));
  const after = await Promise.all(ships.map(inspect));
  const restarts = sum(after.map((now, n) => now[0] - before[n][0]));
  const kills = kernelKills().slice(killed);
  if (restarts) broke("a ship started anew");
  if (after.some(([, running]) => running !== "true")) broke("a ship is not running");
  if (kills.length) broke("the computer killed for memory");
  const result = figures();
  if (result.letters.unanswered) broke("letters not answered within 4 minutes after the work");
  if (result.letters.refused) broke("letters refused");
  const { stdout } = await run("df", ["-k", "/"]);
  const freeDiskGB = Math.round(+stdout.trim().split("\n").at(-1).split(/\s+/)[3] / 1048576);
  const { samples, pages, available: free, since, ...kept } = record;
  report.steps.push({ ...kept, ...result, restarts, kills: kills.length, killed: kills.slice(0, 20), freeDiskGB });
  fs.writeFileSync(path.join(io, `samples-${count}.json`), JSON.stringify(samples));
  console.log(write());
  // A computer on which most ships no longer answer takes no more of them.
  const silent = ships.filter((i) => pages.findLast((p) => p.ship === i)?.ms < 0);
  if (silent.length * 2 > ships.length) { report.skipped = "most ships no longer answer"; break; }
}
watching = false;
await watched;
for (const i of ships) {
  try {
    const { stdout, stderr } = await run("docker", ["logs", "-t", "--tail", "500", container(i)], { maxBuffer: 1 << 26 });
    fs.writeFileSync(path.join(io, `ship-${i}.log`), stdout + stderr);
  } catch { /* A ship that is gone has no log. */ }
}
fs.writeFileSync(path.join(io, "kernel.log"), kernelKills().join("\n"));
console.log(write());
// Red only when nothing was measured.
await leave(report.steps.some((s) => s.work) ? 0 : 1);
