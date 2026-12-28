// As the captain of the ship (the `own-` phases: of the joined computer): `node - PROFILE NODE_ADDRESS PHASE`.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const [profile, address, phase] = process.argv.slice(2);
const call = async (method, path, body) => {
  const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) });
  const t = await r.text();
  if (r.status > 299) console.log("...", method, path, r.status, t.slice(0, 300));
  try { return JSON.parse(t); } catch { return {}; }
};
const sleep = (s) => new Promise((done) => setTimeout(done, s * 1000));
const requests = async () => (await fetch("http://stub:8765/log")).json();
const turns = async (word) => (await requests()).filter((r) => r.turn && r.text.includes(word));
const point = (name, ok, seen = "") => console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` :: ${seen}`}`);
const node = (await call("GET", "/api/shared/machines")).machines[0]?.id;
const binding = { subscriptionId: "s-node", profileId: profile, machineId: node };
const send = (id, text) => call("POST", "/api/shared/inbox/mira/send", { id, text, binding });
const letter = (id) => call("GET", `/api/shared/inbox/mira/letters/${id}`);
async function settled(id, seconds) {
  for (let left = seconds; left > 0; left -= 2) {
    const got = await letter(id);
    if (["completed", "abandoned", "failed"].includes(got.deliveryState)) return got;
    await sleep(2);
  }
  return letter(id);
}
async function once(name, id, word, seconds) {
  const got = await settled(id, seconds);
  const asked = await turns(word);
  point(name, got.deliveryState === "completed" && asked.length === 1 && got.responseText === `STUB-${asked[0]?.n}`, `${asked.length} requests ${JSON.stringify(got)}`);
  return asked;
}
if (phase === "crew") {
  const now = (await call("GET", "/api/project")).records?.["shared/crew"];
  const captain = (now?.value.members ?? []).find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
  await call("POST", "/api/project", { "shared/crew": { revision: now?.revision ?? 0, value: { ...now?.value, locale: "en",
    machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }, { id: node, name: "Node", platform: "Linux", online: true, ownerId: "captain" }],
    subscriptions: [{ id: "s-node", name: "Walk", provider: "Claude", ownerId: "captain", machineId: node, profileId: profile, enabled: true }],
    members: [captain, { id: "mira", name: "Mira", kind: "agent", role: "Developer", machineId: node, subscriptionId: "s-node" }] } } });
}
if (phase === "letter") {
  await send("p1", "ALPHAWORD");
  const asked = await once("a letter to an agent of the joined computer is answered, one request", "p1", "ALPHAWORD", 180);
  point("it was asked from the joined computer", asked[0]?.from?.includes(address), `${asked[0]?.from} ${address}`);
}
if (phase === "task") {
  const board = (await call("GET", "/api/project")).records?.["shared/assignments"];
  await call("POST", "/api/project", { "shared/assignments": { revision: board?.revision ?? 0, value: { scope: "stand", ...board?.value, items: [...(board?.value.items ?? []),
    { id: "t-code", title: "Add a file", detail: "MAKE-ONE", status: "pending", code: true, ownerIds: ["mira"], acceptanceCriteria: "The file is in the task branch" }] } } });
  for (let left = 240; left > 0 && !(await turns("MAKE-ONE")).length; left -= 2) await sleep(2);
  await sleep(20);
  const asked = await turns("MAKE-ONE");
  point("the task with code ran on the joined computer", asked.length > 0 && asked[0].from?.includes(address), `${asked.length} requests`);
}
if (phase === "away-send") await send("p2", "BRAVOWORD SLOW40");
if (phase === "away-check") await once("the computer gone for 90 s and back: the answer comes, no second request", "p2", "BRAVOWORD", 240);
if (phase === "gone-send") await send("p3", "GAMMAWORD SLOW60");
if (phase === "gone-check") {
  await call("POST", "/api/shared/machines/fleet/revoke", { machine: node });
  await sleep(120);
  const got = await letter("p3");
  const asked = await turns("GAMMAWORD");
  console.log("... removed mid-turn:", JSON.stringify(got));
  point("the computer removed mid-turn: its letter is not left running, no second request", ["abandoned", "failed"].includes(got.deliveryState) && asked.length === 1, `${asked.length} requests ${got.deliveryState}`);
}
if (phase === "own-crew") {
  const now = (await call("GET", "/api/project")).records?.["shared/crew"];
  const captain = (now?.value.members ?? []).find((m) => m.kind === "human") ?? { id: "captain", name: "Stand Node", role: "Owner", kind: "human" };
  await call("POST", "/api/project", { "shared/crew": { revision: now?.revision ?? 0, value: { ...now?.value, locale: "en",
    machines: [{ id: "local", name: "Node", platform: "Linux", online: true }],
    subscriptions: [{ id: "s-own", name: "Own", provider: "Claude", ownerId: "captain", machineId: "local", profileId: profile, enabled: true }],
    members: [captain, { id: "mira", name: "Mira", kind: "agent", role: "Developer", machineId: "local", subscriptionId: "s-own" }] } } });
}
if (phase === "own-send") await call("POST", "/api/shared/inbox/mira/send", { id: "o1", text: "DELTAWORD SLOW75", binding: { subscriptionId: "s-own", profileId: profile, machineId: "local" } });
if (phase === "own-check") {
  const asked = await once("the computer's own agent of the same name goes on and is answered", "o1", "DELTAWORD", 240);
  const ships = (await requests()).filter((r) => /ALPHAWORD|BRAVOWORD|GAMMAWORD/.test(r.text));
  point("two miras: neither talk has a word of the other", !/ALPHAWORD|BRAVOWORD|GAMMAWORD/.test(asked[0]?.text) && !ships.some((r) => r.text.includes("DELTAWORD")), asked[0]?.text?.slice(-300));
}
