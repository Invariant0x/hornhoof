// A ship with a year of work and twenty agents (endurance.md, part 1): the letters of the year and a full board are
// laid into it, then it is measured. Usage: node year.mjs CHANNEL; SHIPS_IO is where the figures go. It ends with 1
// on a letter refused or unanswered, or a page over 2 s.
import fs from "node:fs";
import path from "node:path";
import { address, container, docker, drain, installer, io, letter, onServer, patch, refused, restart, seed, sent, session, sh, startModel, unpack } from "./stand.mjs";

const LETTERS = +(process.env.YEAR_LETTERS ?? 80_000);
const ids = Array.from({ length: 20 }, (_, i) => `a${String(i).padStart(2, "0")}`);
const WORDS = "coffee beans roast batch order delivery page payment store packing client letter date layout check budget review supplier grind taste".split(" ");

// Runs inside the ship: the log as `shared/inbox` keeps it, about 1 MB a file, and everything in it done with.
// A question and its answer by turns; every fourth pair is the first officer's, so that one talk is long.
const PLANT = `
const fs = require("fs");
const [count, ids, words] = JSON.parse(process.argv[2]);
let random = 1;
const rand = () => (random = (random * 48271) % 2147483647) / 2147483647;
const prose = (length) => { let text = ""; while (text.length < length) text += words[Math.floor(rand() * words.length)] + " "; return text.slice(0, length).trim() + "."; };
const length = () => { const r = rand(); return r < 0.6 ? 20 + rand() * 120 : r < 0.9 ? 200 + rand() * 900 : r < 0.99 ? 1500 + rand() * 3000 : 9000 + rand() * 5000; };
const captain = { kind: "person", id: "captain", name: "Owner" };
const agent = (id) => ({ kind: "agent", id, name: "Agent " + id });
const now = Date.now(), year = 365 * 864e5;
let piece = [], size = 0, pieces = 0, at = 0;
const write = () => { fs.writeFileSync("/data/state/inbox." + pieces++ + ".json", JSON.stringify(piece)); piece = []; size = 0; };
for (let i = 0; i < count; i++) {
  const pair = Math.floor(i / 2), answer = i % 2 === 1;
  const one = pair % 4 ? ids[pair % ids.length] : ids[0];
  const other = ids[(pair + 1) % ids.length];
  const from = pair % 10 === 9 ? agent(answer ? other : one) : answer ? agent(one) : captain;
  const to = pair % 25 === 1 ? "group:crew" : pair % 10 === 9 ? (answer ? one : other) : answer ? "captain" : one;
  at = Math.round(now - year + ((year - 3600e3) * i) / count);
  const letter = { id: "y" + i, from, to: [to], text: prose(length()), at };
  piece.push(letter);
  size += letter.text.length + 256;
  if (size > 1000000) write();
}
if (piece.length) write();
const agents = Object.fromEntries(ids.map((id) => [id, { upto: at, open: [] }]));
const seen = { captain: Object.fromEntries([...ids, "group:crew"].map((talk) => [talk, now - 7 * 864e5])) };
fs.writeFileSync("/data/state/inbox.json", JSON.stringify({ agents, seen, groups: [] }));
`;

const PAGES = [
  ["index", "/"], ["project", "/api/project"], ["summary", "/api/shared/inbox/summary"],
  ["long talk", "/api/shared/inbox/letters?with=a00&limit=50"],
  ["half a year back", `/api/shared/inbox/letters?with=a00&before=${Date.now() - 182 * 864e5}&limit=50`],
  ["common room", "/api/shared/inbox/letters?with=group:crew&limit=50"], ["groups", "/api/shared/inbox/groups"],
];

/** Five times over: the middle and the worst, and the first, which after a start reads what is on the disk. */
async function timed(work) {
  const times = [];
  for (let i = 0; i < 5; i++) {
    const start = performance.now();
    try { await work(i); times.push(performance.now() - start); } catch { times.push(30_000); }
  }
  const sorted = [...times].sort((a, b) => a - b);
  return { ms: Math.round(sorted[2]), worst: Math.round(sorted[4]), first: Math.round(times[0]) };
}

const inShip = (script) => docker("exec", container(1), "sh", "-c", script).trim();
const figures = [];
async function look(label) {
  const pages = {};
  for (const [name, route] of PAGES) {
    let last = { status: 0, text: "" };
    const times = await timed(async () => { last = await (await session(1))("GET", route); });
    pages[name] = { ...times, bytes: Buffer.byteLength(last.text), status: last.status };
  }
  pages["send a letter"] = { ...(await timed((i) => letter(1, ids[i]))), status: sent.at(-1).status };
  const at = {
    label,
    serverMB: Math.round(+onServer(1, "awk '/VmRSS/{print $2}' $p/status").split("\n")[0] / 1024),
    memoryMB: Math.round(+inShip("cat /sys/fs/cgroup/memory.current") / 2 ** 20),
    dataMB: Math.round(+inShip("du -sbc /data /var/lib/hornhoof-private 2>/dev/null | tail -1 | cut -f1") / 2 ** 20),
    pages,
  };
  figures.push(at);
  fs.writeFileSync(path.join(io, "figures.json"), JSON.stringify(figures, null, 1));
  console.log(label, `server ${at.serverMB} MB`, `data ${at.dataMB} MB`, Object.entries(pages).map(([k, v]) => `${k} ${v.ms}/${v.worst}ms`).join(", "));
}

const script = unpack(process.argv[2]);
const made = await installer(script, 1, "install", "100", "100", "10");
if (!made.ok) throw new Error(made.text.slice(-2000));
startModel([1]);
const call = await seed(1, ids);
const goals = ["Sales", "Site", "Production", "Support"];
await patch(call, "shared/goals", (old) => ({ ...old, name: "Coffee", title: "Sell our coffee online", result: "The first paid order is delivered", confirmed: true, board: { v: 1, label: "Summary", glyph: "overview", blocks: [] } }));
await patch(call, "shared/assignments", (old) => ({ ...old, scope: old.scope ?? "initial", subgoals: goals.map((title, i) => ({ id: `g${i}`, title, reason: "The goal of the voyage" })),
  items: Array.from({ length: 1000 }, (_, i) => ({ id: `y-${i}`, goalId: `g${i % 4}`, title: `Task ${i}`, detail: WORDS.join(" "), ownerIds: [ids[i % ids.length]], status: "done" })) }));
sh("docker", ["exec", "-i", container(1), "node", "-", JSON.stringify([LETTERS, ids, WORDS])], { input: PLANT });
// Started anew, the server reads what was laid.
await restart(1);
await look("the year");
for (let i = 0; i < 100; i++) await letter(1, ids[i % ids.length]);
const drained = await drain([1], 600);
await look("after a hundred letters");
await restart(1);
await look("after a restart");

const bad = [];
if (refused().length) bad.push("a letter was refused");
if (drained.left[0]) bad.push("a letter is unanswered");
if (figures.some((f) => Object.values(f.pages).some((p) => p.worst > 2000 || ![200, 201].includes(p.status)))) bad.push("a page over 2 s or not given");
const verdict = { bad, letters: LETTERS, sent: sent.length, drained, refused: refused().slice(0, 5) };
fs.writeFileSync(path.join(io, "verdict.json"), JSON.stringify(verdict, null, 1));
console.log(JSON.stringify(verdict));
fs.writeFileSync(path.join(io, "address"), address(1));
process.exit(bad.length ? 1 : 0);
