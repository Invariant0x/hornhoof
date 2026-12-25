// Inside the ship: node --input-type=module - <phase>. Prints one line per point.
const base = "http://127.0.0.1:8080", model = "http://gitstand:8765";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const call = async (method, path, body) => { const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) }); const t = await r.text(); if (!r.ok) throw new Error(`${method} ${path} ${r.status} ${t.slice(0, 300)}`); return t ? JSON.parse(t) : {}; };
const records = async () => (await call("GET", "/api/project")).records;
// The server writes the board too: a write on a stale revision is tried again.
const write = async (name, edit) => { for (let i = 0; ; i++) { const now = (await records())[name]; try { return await call("POST", "/api/project", { [name]: { revision: now?.revision ?? 0, value: edit(now?.value ?? {}) } }); } catch (e) { if (i > 3) throw e; await sleep(500); } } };
const board = async () => (await records())["shared/assignments"].value;
const items = async () => (await board()).items;
const log = async () => (await fetch(model + "/log")).json();
const next = (reply) => fetch(model + "/next", { method: "POST", body: JSON.stringify({ reply }) });
const sleep = (s) => new Promise((r) => setTimeout(r, s < 100 ? s * 1000 : s));
// A window is only an upper bound: a slow machine says SLOW before the FAIL it causes.
const WINDOW = 240;
const until = async (what, ok) => { for (const end = Date.now() + WINDOW * 1000; Date.now() < end; await sleep(1)) if (await ok()) return true; console.log(`SLOW ${WINDOW}s ${what}`); return false; };
const say = (point, ok, words) => console.log(`${ok ? "PASS" : "FAIL"} ${point} - ${words}`);
const task = (goalId, title, owner) => ({ goalId, title, detail: "Change nothing", acceptanceCriteria: "A reply", ownerIds: [owner] });
const reply = (...add) => JSON.stringify({ action: "tasks", add });
const done = () => write("shared/assignments", (v) => ({ ...v, items: v.items.map((i) => ({ ...i, status: "done" })) }));
const goal = (id, title) => write("shared/assignments", (v) => ({ ...v, subgoals: [...(v.subgoals ?? []), { id, title, reason: "Stand" }] }));
const phase = process.argv[2];

if (phase === "seed") {
  const profile = (await call("GET", "/api/shared/providers/profiles")).profiles.find((p) => p.kind === "local_model").id;
  const sub = { id: "sub-stub", name: "Stub", provider: "Local model", ownerId: "captain", machineId: "local", profileId: profile, enabled: true };
  const agent = (id, name, role, extra = {}) => ({ id, name, kind: "agent", role, machineId: "local", subscriptionId: "sub-stub", ...extra });
  await write("shared/crew", (v) => ({ ...v, machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }], subscriptions: [sub], members: [...(v.members?.length ? v.members : [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }]), agent("mira", "Mira", "First officer"), agent("dev", "Anna", "Developer", { managerId: "mira" }), agent("qa", "Oleg", "Tester", { managerId: "mira" })] }));
  await write("shared/goals", () => ({ name: "Stand", title: "The shop takes orders", board: { v: 2, glyph: "flag", label: "Work", primary: "review", blocks: [{ id: "review", kind: "metric", source: "results", title: "Responses", description: "For review", caption: "Ready" }] } }));
  await next(reply(task("g1", "Stand task A", "dev"), task("g1", "Stand task of nobody", "nobody")));
  await write("shared/assignments", () => ({ scope: "site", subgoals: [{ id: "g1", title: "First file", reason: "A start is needed" }], items: [] }));
}
if (phase === "first") {
  await until("the first letter about the board", async () => (await log()).boards.length > 0);
  await sleep(6);
  let { boards } = await log();
  const team = ["- mira «Mira»", "- dev «Anna»", "- qa «Oleg»"];
  say(1, boards.length === 1 && team.every((t) => boards[0].includes(t)), `letters about the board: ${boards.length}, team named: ${team.filter((t) => boards[0]?.includes(t)).length} of 3`);
  await until("a task on the board", async () => (await items()).length > 0);
  await until("the work letter of task A", async () => (await log()).works.some((w) => w.includes("Stand task A")));
  const made = await items(), worked = (await log()).works.some((w) => w.includes("Stand task A"));
  say(2, made.length === 1 && String(made[0].ownerIds) === "dev" && worked, `tasks on the board: ${made.map((i) => `${i.title} -> ${i.ownerIds}`).join("; ") || "none"}, work letter: ${worked ? "got" : "none"}`);
  await sleep(4);
  await next("Nothing to add.");
  const before = (await log()).boards.length;
  await done();
  await until("the letter after the task was done", async () => (await log()).boards.length > before);
  await sleep(8);
  const after = (await log()).boards.length;
  say(3, before === 1 && after === 2, `letters before the task was done: ${before}, after: ${after}`);
  await sleep(8);
  const quiet = (await log()).boards.length, count = (await items()).length;
  say(4, quiet === 2 && count === 1, `after a reply in words and four ticks: letters ${quiet}, tasks ${count}`);
}
if (phase === "ask") {
  await next(reply(task("g2", "Stand task B", "dev")));
  const before = (await log()).boards.length;
  await goal("g2", "Second file");
  await until("the letter about the new sub-goal", async () => (await log()).boards.length > before);
}
if (phase === "after-restart") {
  await until("task B after the restart", async () => (await items()).some((i) => i.title === "Stand task B"));
  await sleep(8);
  const twice = (await items()).filter((i) => i.title === "Stand task B").length;
  say(5, twice === 1, `task B on the board after the restart: ${twice}. The restart falls right after the model answered; whether before or after the tick read the reply is not seen from outside`);
}
if (phase === "pause") {
  await sleep(4);
  const control = () => call("GET", "/api/shared/control");
  await call("POST", "/api/shared/control/pause", { generation: (await control()).generation });
  await next("Nothing to add.");
  const before = (await log()).boards.length;
  await done();
  await goal("g3", "Third file");
  await sleep(12);
  const paused = (await log()).boards.length;
  await call("POST", "/api/shared/control/resume", { generation: (await control()).generation });
  await until("a letter after the resume", async () => (await log()).boards.length > paused);
  const resumed = (await log()).boards.length;
  say(6, paused === before && resumed === before + 1, `letters on pause: ${paused - before}, after resume: ${resumed - paused}`);
}
if (phase === "accept") {
  await fetch(model + "/accept", { method: "POST" });
  await write("shared/assignments", (v) => ({ ...v, items: [...v.items, { id: "t-c", goalId: "g1", title: "Stand task C", detail: "Change nothing", ownerIds: ["dev"], status: "pending" }] }));
  await until("the result of task C accepted", async () => (await items()).find((i) => i.id === "t-c")?.status === "done");
  await sleep(6);
  const task = (await items()).find((i) => i.id === "t-c");
  const told = (await log()).results.filter((r) => r.includes("Task t-c:")).length;
  say(7, task?.status === "done" && task.output?.text === "Done." && task.output.agentId === "dev" && told === 1, `the result of dev: status ${task?.status}, letters to the first officer ${told}`);
}
