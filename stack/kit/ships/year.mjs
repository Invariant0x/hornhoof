// A year in hours (endurance.md, part 1): one ship of the installer, twenty agents. Four go the real way, through
// their lines; the turns of the other sixteen are taken as an open page takes them (claim, complete), with no
// program. Usage: node year.mjs CHANNEL; SHIPS_IO is where the figures go. It ends with 1 on a lost or doubled
// letter, a disk over its size or a page over 2 s.
import fs from "node:fs";
import path from "node:path";
import { askedAgain, address, container, docker, installer, io, note, notes, onServer, owner, session, startModel, unpack, wait } from "./stand.mjs";
import { gone, look, record } from "./yearlook.mjs";
import { kindOf, prose, reply } from "./yearmind.mjs";

const TARGET = +(process.env.YEAR_TURNS ?? 40_000);
const MINUTES = +(process.env.YEAR_MINUTES ?? 34);
const DISK_GB = 10;
const ids = Array.from({ length: 20 }, (_, i) => `a${String(i).padStart(2, "0")}`);
const REAL = ["a01", "a02", "a03", "a04"];
const TAB = ids.filter((id) => !REAL.includes(id));
const bindings = {};
const sent = new Map(); // token -> { agent, accepted }
const unsure = new Map(); // token -> agent: its complete got no answer
const kept = {}; // token -> the ship's own record of a letter whose complete got no answer
const done = new Map(); // token -> completes that were taken
const unplanned = {};
let turns = 0, serial = 0, sending = true, going = true, paused = false, busy = 0, chain = 0;

async function seed() {
  const { call, profile } = await owner(1);
  for (const id of ids) bindings[id] = { subscriptionId: REAL.includes(id) ? "s" : "tab", machineId: "local", profileId: REAL.includes(id) ? profile : "p-tab" };
  const patch = async (key, value) => {
    const now = (await call("GET", "/api/project")).json.records?.[key];
    const answer = await call("POST", "/api/project", { [key]: { revision: now?.revision ?? 0, value: value(now?.value ?? {}) } });
    if (answer.status > 299) throw new Error(`${key}: ${answer.status} ${answer.text.slice(0, 300)}`);
  };
  const subscription = (id, profileId) => ({ id, name: `Stand-in ${id}`, provider: "Local model", ownerId: "captain", machineId: "local", profileId, enabled: true });
  const agents = ids.map((id, i) => ({ id, name: `Agent ${id}`, role: i ? "Engineer" : "First officer", kind: "agent", machineId: "local", subscriptionId: bindings[id].subscriptionId, ...(i ? { managerId: "a00" } : {}) }));
  await patch("shared/crew", (old) => ({ ...old, locale: "en", machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
    subscriptions: [subscription("s", profile), subscription("tab", "p-tab")],
    members: [old.members?.find((m) => m.kind === "human") ?? { id: "captain", name: "Owner", role: "Owner", kind: "human" }, ...agents] }));
  // Assigned while on, then switched off: the server seats nobody on it, and its letters wait for the "page".
  await patch("shared/crew", (old) => ({ ...old, subscriptions: old.subscriptions.map((x) => (x.id === "tab" ? { ...x, enabled: false } : x)) }));
  const goals = ["Sales", "Site", "Production", "Support"];
  await patch("shared/goals", (old) => ({ ...old, name: "Coffee", title: "Sell our coffee online", result: "The first paid order is delivered", confirmed: true, board: { v: 1, label: "Summary", glyph: "overview", blocks: [] } }));
  await patch("shared/assignments", (old) => ({ ...old, scope: old.scope ?? "initial", subgoals: goals.map((title, i) => ({ id: `g${i}`, title, reason: "The goal of the voyage" })), items: [] }));
  let revision = 0;
  for (let i = 0; i < 4; i++) {
    const made = await call("POST", "/api/shared/departments", { expectedRevision: revision, department: { name: goals[i], purpose: goals[i], agentIds: ids.filter((_, n) => n % 4 === i), personIds: [] } });
    revision = made.json.revision ?? revision;
  }
  await call("POST", "/api/shared/welcome/ship", { name: "Year" });
}
/** A letter of the captain's. What got no answer is sent again under its own id, as a page does. */
async function send(agent, token = `L#${++serial}`, more = "") {
  sent.set(token, { agent, accepted: false });
  const to = sent.get(token);
  const text = `${token}. ${prose(Math.random() < 0.95 ? 20 + Math.random() * 600 : 4000)}${more}`;
  while (going) {
    try {
      const call = await session(1);
      const answer = await call("POST", `/api/shared/inbox/${agent}/send`, { id: `p${token.slice(2)}`, text, binding: bindings[agent] });
      if (answer.status < 300) return void (to.accepted = true);
      // A ship that has just come back asks for a new sign-in: the same letter goes again.
      if (answer.status === 401 || answer.status === 403) continue;
      return note("refused.jsonl", { token, agent, status: answer.status, why: answer.text.slice(0, 200) });
    } catch { await wait(3); }
  }
}

/** One turn of an agent with no program, as an open page takes it. */
async function turn(agent) {
  const call = await session(1);
  const claimAt = Date.now();
  const claimed = await call("POST", `/api/shared/inbox/${agent}/claim`, { binding: bindings[agent], holder: "tab" });
  if (claimed.status !== 200 || !claimed.json.claimed) return false;
  const batch = claimed.json.batch;
  const letters = batch.letters.map((l) => l.text).join("\n");
  const context = (batch.crewContext ?? "").split("\n").filter((l) => !l.startsWith('{"agent"')).join("\n");
  const kind = kindOf(/A moment of your own/.test(letters) ? letters : `${context}\n${letters}`);
  const tokens = [...new Set(letters.match(/L#\d+/g) ?? [])].filter((t) => sent.has(t));
  chain = Math.max(chain, ...[...letters.matchAll(/\[h=(\d+)\]/g)].map((m) => +m[1]));
  // Every claim that was given and what its complete came to, with times: what a lost letter is judged by.
  const taken = { agent, claimId: batch.claimId, tokens, claimAt, completeAt: Date.now() };
  let complete;
  try {
    complete = await call("POST", `/api/shared/inbox/${agent}/complete`, { claimId: batch.claimId, responseText: reply(kind, `${context}\n${letters}`), binding: batch.binding });
  } catch (error) {
    note("tabs.jsonl", { ...taken, failed: String(error.message).slice(0, 200) });
    // The answer to the driver may have died with the server after the server kept the complete: the ship says.
    for (const token of tokens) unsure.set(token, agent);
    throw error;
  }
  note("tabs.jsonl", { ...taken, status: complete.status, answeredAt: Date.now() });
  if (complete.status > 299) {
    note("refused.jsonl", { agent, kind, status: complete.status, why: complete.text.slice(0, 200) });
    return false;
  }
  turns++;
  if (!tokens.length && !/Q#\d+/.test(letters)) unplanned[kind] = (unplanned[kind] ?? 0) + 1;
  for (const token of tokens) done.set(token, (done.get(token) ?? 0) + 1);
  return true;
}

/** An agent without a program: a letter when it has nothing, then its turn. */
async function page(agent) {
  let empty = true;
  while (going) {
    if (paused) { await wait(0.2); continue; }
    busy++;
    try {
      if (empty && sending) await send(agent);
      empty = !(await turn(agent));
    } catch { empty = false; await wait(2); }
    busy--;
    if (empty && !sending) await wait(1);
  }
}

/** The four real lines: a letter every few seconds; one in five asks them to ask a colleague once. */
async function captain() {
  for (let n = 0; going; n++) {
    if (sending && !paused) {
      const agent = REAL[n % 4], token = `L#${++serial}`;
      busy++;
      await send(agent, token, n % 5 ? "" : ` Ask Agent ${REAL[(n + 1) % 4]} one thing.`);
      busy--;
      if (n % 25 === 0) await (await session(1))("POST", "/api/shared/inbox/groups/crew/messages", { text: `To all, Q#0: ${prose(100)}`, clientId: `g${n}` }).catch(() => {});
    }
    await wait(4);
  }
}

const assignments = async () => (await (await session(1))("GET", "/api/project")).json.records?.["shared/assignments"];
const TASKS = 1000;
const added = new Set(); // ids the board took
let tasks = 0;
/** The board, as a person keeps it by hand: forty tasks more up to a thousand, and those of the last time closed. */
async function board() {
  while (going) {
    await wait(10);
    if (paused || !sending) continue;
    busy++;
    try {
      const record = await assignments();
      const closed = record.value.items.map((item) => (item.id.startsWith("y-") && item.status !== "done" && item.status !== "cancelled" ? { ...item, status: "done" } : item));
      const more = Array.from({ length: Math.min(40, TASKS - tasks) }, () => ({ id: `y-${++tasks}`, goalId: `g${tasks % 4}`, title: `${prose(30)} ${tasks}`, detail: prose(50 + Math.random() * 600), ownerIds: [TAB[tasks % TAB.length]], status: "pending" }));
      const answer = await (await session(1))("POST", "/api/project", { "shared/assignments": { revision: record.revision, value: { ...record.value, items: [...closed, ...more] } } });
      if (answer.status > 299) {
        note("tasks.jsonl", { status: answer.status, why: answer.text.slice(0, 200) });
        tasks -= more.length;
      } else for (const item of more) added.add(item.id);
    } catch (error) { note("tasks.jsonl", { why: String(error.message).slice(0, 200) }); }
    busy--;
  }
}

const answeredByLines = () => new Set(notes("turns.jsonl").filter((t) => t.phase === "answered").map((t) => t.token));
const lost = () => {
  const lines = answeredByLines();
  return [...sent].filter(([token, s]) => s.accepted && !done.has(token) && !lines.has(token) && kept[token]?.state !== "completed").map(([token, s]) => `${token} ${s.agent}`);
};
const twice = () => [...[...done].filter(([, n]) => n > 1).map(([t]) => t), ...askedAgain().finished];

const figures = [];
const start = Date.now();
const minutes = () => (Date.now() - start) / 60_000;
const lineTurns = () => notes("turns.jsonl").filter((t) => t.phase === "answered").length;
/** The figures of one moment, with the ship at rest for them. */
async function checkpoint(label) {
  paused = true;
  for (let i = 0; busy && i < 600; i++) await wait(0.1);
  const value = (await assignments())?.value ?? {};
  const items = value.items ?? [];
  const left = gone();
  const here = new Set([...items.map((item) => item.id), ...left]);
  const at = { label, tasks: { all: items.length, done: items.filter((item) => item.status === "done").length, refused: notes("tasks.jsonl").length, left: left.length, past: Object.values(value.past ?? {}).reduce((sum, n) => sum + n, 0), missing: [...added].filter((id) => !here.has(id)).length }, minutes: +minutes().toFixed(1), turns: turns + lineTurns(), tabTurns: turns, letters: sent.size, chain, unplanned: { ...unplanned, lines: notes("other.jsonl").length }, ...(await look()) };
  paused = false;
  figures.push(at);
  fs.writeFileSync(path.join(io, "figures.json"), JSON.stringify(figures, null, 1));
  console.log(label, `${at.minutes} min`, `${at.turns} turns`, `${at.tasks.all} tasks`, `server ${at.serverMB} MB`, `data ${at.disk["/data"] >> 20} MB`, Object.entries(at.pages).map(([k, v]) => `${k} ${v.ms}ms/${v.bytes >> 10}k`).join(", "));
  return at;
}

/** What the ship itself holds of each letter whose complete got no answer. */
function ask() {
  for (const [token, agent] of unsure) kept[token] ??= record(agent, token);
}

/** kill -9 of the server in the middle of turns: the container comes back by itself. */
async function kill() {
  const before = turns;
  onServer(1, "kill -9 ${p#/proc/}");
  const down = Date.now();
  for (let up = false; !up && Date.now() - down < 120_000;) {
    await wait(2);
    try { up = (await fetch(`${address(1)}/api/health`, { signal: AbortSignal.timeout(3000) })).ok; } catch { /* Not yet. */ }
  }
  const backAt = Date.now();
  await wait(5);
  ask();
  return { atTurns: before, at: down, backAt, backSeconds: Math.round((backAt - down) / 1000) };
}

const script = unpack(process.argv[2]);
const made = await installer(script, 1, "install", "100", "100", String(DISK_GB));
if (!made.ok) throw new Error(made.text.slice(-2000));
fs.writeFileSync(path.join(io, "ctl.json"), "{}");
startModel([1]);
await seed();
await checkpoint("start");
const drivers = [...TAB.map(page), captain(), board()];
let next = TARGET / 10, lastLook = minutes(), killed;
while (turns < TARGET && minutes() < MINUTES) {
  await wait(2);
  if (turns >= next || minutes() - lastLook >= 4) {
    await checkpoint(`tenth ${Math.round((turns / TARGET) * 10)}`);
    next = turns + TARGET / 10;
    lastLook = minutes();
  }
  if (!killed && (turns >= TARGET * 0.92 || minutes() >= MINUTES * 0.92)) killed = await kill();
}
sending = false;
ask();
for (let i = 0; i < 90 && lost().length; i++) await wait(10);
going = false;
await Promise.all(drivers);
const end = await checkpoint("end");
await wait(90);
await checkpoint("at rest");
docker("restart", container(1));
await wait(20);
const after = await checkpoint("after a restart");
const refused = notes("refused.jsonl");
const bad = [];
if (lost().length) bad.push("a letter is lost");
if (twice().length) bad.push("a letter was answered twice");
if (figures.some((f) => f.tasks.missing)) bad.push("a task is neither on the board nor in the ship's files");
if (figures.some((f) => f.disk["/data"] + f.disk["/var/lib/hornhoof-private"] > DISK_GB * 2 ** 30)) bad.push("the disk grew over its size");
if (figures.some((f) => Object.values(f.pages).some((p) => p.worst > 2000 || p.status !== 200))) bad.push("a page over 2 s or not given");
const hours = minutes() / 60;
// The ship's own record of every letter called lost or twice, and the times of the lines' turns of the twice.
const named = [...lost().slice(0, 20), ...twice().slice(0, 20)].map((line) => line.split(" ")[0]);
const proof = Object.fromEntries(named.map((token) => [token, {
  agent: sent.get(token)?.agent,
  ship: record(sent.get(token)?.agent, token),
  tabs: notes("tabs.jsonl").filter((t) => t.tokens.includes(token)),
  lines: notes("turns.jsonl").filter((t) => t.token === token).map(({ t, phase }) => ({ t, phase })),
}]));
const verdict = { bad, proof, completeUnanswered: kept, turns: end.turns, target: TARGET, ofAYear: +(end.turns / TARGET).toFixed(2), lost: lost().slice(0, 20), lostCount: lost().length, twice: twice().slice(0, 20), twiceCount: twice().length, cutAndAskedAgain: askedAgain().cut.length, killed, refused: refused.length, refusedFirst: refused.slice(0, 5), longestChain: chain,
  shipsOwnPerHour: Object.fromEntries(Object.entries(after.unplanned).map(([k, v]) => [k, Math.round(v / hours)])) };
fs.writeFileSync(path.join(io, "verdict.json"), JSON.stringify(verdict, null, 1));
console.log(JSON.stringify(verdict));
fs.writeFileSync(path.join(io, "address"), address(1));
process.exit(bad.length ? 1 : 0);
