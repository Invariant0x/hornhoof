// The common cases of one client, as the captain at the ship sees them: letters and commands in, answers and the
// model's requests out. `node - PROFILE PROVIDER PHASE`; PHASE: common, cut-send,
// cut-check, long, role, slow, crowd, task, quiet; of the core's program: talk, program-send, program-check,
// kill-send, kill-check, still.
import http from "node:http";
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const [profile, provider, phase] = process.argv.slice(2);
const call = async (method, path, body) => {
  const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) });
  const t = await r.text();
  if (r.status > 299) console.log("...", method, path, r.status, t.slice(0, 300));
  try { return JSON.parse(t); } catch { return {}; }
};
const sleep = (s) => new Promise((done) => setTimeout(done, s * 1000));
const requests = async () => (await fetch("http://stub:8765/log")).json();
const about = async (word) => (await requests()).filter((r) => r.text.includes(word));
const turns = async (word) => (await about(word)).filter((r) => r.turn);
const point = (name, ok, seen = "") => console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` :: ${seen}`}`);

const agent = (id, name) => ({ id, name, kind: "agent", role: "Developer", machineId: "local", subscriptionId: "s-walk" });
const binding = { subscriptionId: "s-walk", profileId: profile, machineId: "local" };
const send = (to, id, text) => call("POST", `/api/shared/inbox/${to}/send`, { id, text, binding });
const letter = (to, id) => call("GET", `/api/shared/inbox/${to}/letters/${id}`);
// OpenCode is slow to come up on a loaded machine: it is waited for longer.
async function answered(to, id, seconds = provider === "Local model" ? 600 : 240) {
  for (let left = seconds; left > 0; left -= 2) {
    const got = await letter(to, id);
    if (["completed", "abandoned", "failed"].includes(got.deliveryState)) return got;
    await sleep(2);
  }
  return letter(to, id);
}

if (phase === "common") {
  const now = (await call("GET", "/api/project")).records?.["shared/crew"];
  const captain = (now?.value.members ?? []).find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
  const made = await call("POST", "/api/project", { "shared/crew": { revision: now?.revision ?? 0, value: { ...now?.value, locale: "en",
    machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
    subscriptions: [{ id: "s-walk", name: "Walk", provider, ownerId: "captain", machineId: "local", profileId: profile, enabled: true }],
    members: [captain, agent("mira", "Mira"), agent("lev", "Lev")] } } });

  if (!(await call("GET", "/api/project")).records?.["shared/crew"]?.value.members?.some((m) => m.id === "mira")) throw Error("no crew: " + JSON.stringify(made));
  await send("mira", "a1", "ALPHAWORD SLOW8");
  await send("lev", "b1", "BRAVOWORD SLOW8");
  const [a, b] = await Promise.all([answered("mira", "a1"), answered("lev", "b1")]);
  point("two-agents answered", a.deliveryState === "completed" && b.deliveryState === "completed", JSON.stringify([a, b]));
  point("two-agents nothing of the other in a request", (await about("ALPHAWORD")).length > 0 && !(await about("ALPHAWORD")).some((r) => r.text.includes("BRAVOWORD")), "");
  const [ra, rb] = [(await turns("ALPHAWORD"))[0], (await turns("BRAVOWORD"))[0]];
  point("two-agents at once", ra && rb && Math.abs(ra.at - rb.at) < 8000, `${ra?.at} ${rb?.at}`);

  const before = (await turns("ALPHAWORD")).length;
  await send("mira", "a1", "ALPHAWORD SLOW8");
  await sleep(20);
  const again = await letter("mira", "a1");
  point("repeat no request", before > 0 && (await turns("ALPHAWORD")).length === before && again.responseText === a.responseText, `${before} -> ${(await turns("ALPHAWORD")).length}`);

  const crew = (await call("GET", "/api/project")).records["shared/crew"].value;
  const mira = crew.members.find((m) => m.id === "mira");
  await call("POST", "/api/shared/crew/reset-memory", { memberId: "mira", expectedResetAt: mira.memoryResetAt ?? 0 });
  await sleep(3);
  await send("mira", "a2", "GAMMAWORD");
  const g = await answered("mira", "a2");
  const after = await turns("GAMMAWORD");
  point("143 a turn went through", [a, b, g].every((l) => /STUB-\d+/.test(l.responseText ?? "")), JSON.stringify([a, b, g]));
  point("memory-reset new talk without the former words", g.deliveryState === "completed" && after.length > 0 && !after.some((r) => r.text.includes("ALPHAWORD")), JSON.stringify(g));
}
if (phase === "cut-send") await send("lev", "c1", "DELTAWORD SLOW25 and then say that it is done");
if (phase === "cut-check") {
  const d = await answered("lev", "c1");
  await sleep(10);
  const asked = await turns("DELTAWORD");
  point("cut answer found", d.deliveryState === "completed" && d.responseText === `STUB-${asked[0]?.n}`, JSON.stringify(d));
  point("cut no second request", asked.length === 1, `${asked.length} requests`);
}
// Letters of the core's program. Each case has a word of its own, so its requests are counted apart.
const once = async (to, word, id) => {
  const got = await answered(to, id);
  const asked = await turns(word);
  return { got, asked, ok: got.deliveryState === "completed" && asked.length === 1, seen: `${asked.length} requests ${JSON.stringify(got)}` };
};
if (phase === "talk") {
  await send("mira", "t1", "KAPPAWORD");
  const first = await once("mira", "KAPPAWORD", "t1");
  await send("mira", "t2", "MUWORD");
  const second = await once("mira", "MUWORD", "t2");
  point("one request per letter", first.ok && second.ok, `${first.seen} / ${second.seen}`);
  point("two letters in a row go on in one talk", (second.asked[0]?.text ?? "").includes("KAPPAWORD"), (second.asked[0]?.text ?? "").slice(-300));
}
if (phase === "terminal") {
  const screen = JSON.stringify(await call("POST", "/api/shared/providers/screen", { action: "screen", expectedProfile: profile, agentId: "mira" }));
  point("the terminal of the agent shows its talk", /MUWORD|STUB-\d/.test(screen), screen.slice(0, 600));
}
if (phase === "limit") {
  await send("lev", "q1", "LIMITWORD");
  await sleep(60);
  const had = (await turns("LIMITWORD")).length;
  await sleep(60);
  const [now, got] = [(await turns("LIMITWORD")).length, await letter("lev", "q1")];
  point("a letter at the limit waits and is not sent again", had > 0 && now === had && !["completed", "failed", "abandoned"].includes(got.deliveryState), `${had} -> ${now} requests ${JSON.stringify(got)}`);
}
if (phase === "program-send") await send("mira", "p1", "THETAWORD SLOW20");
if (phase === "program-check") {
  const p = await once("mira", "THETAWORD", "p1");
  point("aicore killed alone mid-turn: the answer is found, no second request", p.ok, p.seen);
}
if (phase === "kill-send") await send("lev", "k1", "IOTAWORD SLOW30");
if (phase === "kill-check") {
  const k = await answered("lev", "k1", 400);
  const asked = await turns("IOTAWORD");
  // The words of the note are the product's (`CUT_NOTE`); told by what they add to the letter.
  const noted = asked.length === 2 && asked[1].text.length > asked[0].text.length;
  point("the container killed: one again, with the note", k.deliveryState === "completed" && noted, `${asked.length} requests ${JSON.stringify(k)}`);
}
if (phase === "stop-send") await send("lev", "x1", "OMEGAWORD SLOW45");
// A pause stops the turn at the program; the letter goes again after it, once.
if (phase === "stop-check") {
  const press = async (way) => call("POST", `/api/shared/control/${way}`, { generation: (await call("GET", "/api/shared/control")).generation });
  const stopped = () => new Promise((done) => http.get({ socketPath: "/data/aicore/socket", path: "/v1/events?after=0" }, (r) => {
    let body = "";
    r.on("data", (c) => (body += c)).on("end", () => done(JSON.parse(body).turns.filter((t) => t.state === "stopped").length));
  }));
  const before = await stopped();
  // A pause stops nothing that is over.
  const held = (await letter("lev", "x1")).deliveryState;
  point("one stop: the turn is still at the model", held === "claimed", held);
  await press("pause");
  await sleep(20);
  const after = await stopped();
  const had = (await turns("OMEGAWORD")).length;
  await press("resume");
  const got = await answered("lev", "x1");
  const asked = (await turns("OMEGAWORD")).length;
  point("one stop: a pause stops the turn, the letter goes again once", after === before + 1 && had === 1 && asked === 2 && got.deliveryState === "completed", `${before}->${after} stopped, ${had}->${asked} requests ${JSON.stringify(got)}`);
}
if (phase === "still") {
  const had = (await requests()).length;
  await sleep(30);
  point("the server restarted: no request", (await requests()).length === had, `${had} -> ${(await requests()).length}`);
}
if (phase === "quiet") {
  const had = (await requests()).length;
  await sleep(600);
  point("ten-minutes-silence no request", (await requests()).length === had, `${had} -> ${(await requests()).length}`);
}
if (phase === "long") {
  await send("mira", "l1", "LONGWORD SLOW150");
  const l = await answered("mira", "l1", 400);
  point("70 a model that answers after 150 s", l.deliveryState === "completed" && (await turns("LONGWORD")).length === 1, JSON.stringify(l));
}
const members = async (edit) => {
  const now = (await call("GET", "/api/project")).records["shared/crew"];
  await call("POST", "/api/project", { "shared/crew": { revision: now.revision, value: { ...now.value, members: edit(now.value.members) } } });
};
if (phase === "role") await members((all) => all.map((m) => (m.id === "lev" ? { ...m, name: "Rolewordlev" } : m)));
if (phase === "slow") {
  await send("lev", "s1", "EPSILONWORD");
  const e = await answered("lev", "s1", 600);
  const asked = await turns("EPSILONWORD");
  point("26 a slow start is waited for", e.deliveryState === "completed" && asked.length === 1, JSON.stringify(e));
  if (provider === "Claude") point("16 the constant block is the new one after a start", (asked[0]?.system ?? "").includes("Rolewordlev"), (asked[0]?.system ?? "").slice(-300));
  if (provider === "Kimi") {
    const screen = JSON.stringify(await call("POST", "/api/shared/providers/screen", { action: "screen", expectedProfile: profile, agentId: "lev" }));
    point("56 no tmux complaint on the screen", screen.includes("EPSILONWORD") && !/tmux/i.test(screen), screen.slice(0, 600));
  }
}
if (phase === "crowd") {
  const names = ["Ada", "Ben", "Cid", "Dot"].map((name) => agent(name.toLowerCase(), name));
  await members((all) => [...all, ...names]);
  const all = ["mira", "lev", ...names.map((m) => m.id)];
  await Promise.all(all.map((id) => send(id, `m-${id}`, `CROWD${id} SLOW15`)));
  const got = await Promise.all(all.map((id) => answered(id, `m-${id}`, 600)));
  point("107 six agents at once under a memory limit, all answered", got.every((l) => l.deliveryState === "completed"), got.map((l) => l.deliveryState).join(" "));
}
if (phase === "task") {
  const board = (await call("GET", "/api/project")).records["shared/assignments"];
  await call("POST", "/api/project", { "shared/assignments": { revision: board?.revision ?? 0, value: { scope: "stand", ...board?.value, items: [...(board?.value.items ?? []),
    { id: "t-walk", title: "TASKWORD", detail: "Say what is in the repository", status: "pending", code: true, ownerIds: ["lev"], acceptanceCriteria: "Said" }] } } });
  for (let left = 300; left > 0 && !(await turns("TASKWORD")).length; left -= 2) await sleep(2);
  await sleep(10);
  const asked = await turns("TASKWORD");
  point("38 the project opencode.json does not take the model away", asked.length > 0 && !(await requests()).some((r) => r.path.startsWith("/own/")), `${asked.length} turns, ${(await requests()).filter((r) => r.path.startsWith("/own/")).length} to the project's own`);
}
