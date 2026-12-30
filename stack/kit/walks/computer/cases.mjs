// As the captain of the ship: `node - NODE_PROFILE PHASE [SHIP_PROFILE]`.
import { ask as tell, call, captain, letters, point, records, save, see, send, sleep, until } from "/stand/talk.mjs";
import fs from "node:fs";

const [profile, phase, home] = process.argv.slice(2);
const owner = await captain();
const node = (await owner("GET", "/api/shared/machines")).value.machines?.[0]?.id;
const why = async () => (await owner("GET", "/api/shared/inbox/summary")).value.why?.mira?.why;
/** Her letters that answer the one with this word. */
const answers = async (word) => (await letters(owner, "mira")).filter((l) => l.from.id === "mira" && l.text.includes(word));
const answered = (word, seconds = 120) => until(seconds, async () => (await answers(word)).length);
const ask = async (word) => {
  const sent = await send(owner, "mira", word);
  return sent.status === 201 && (await answered(word));
};
const once = async (...words) => {
  const counts = await Promise.all(words.map(async (word) => (await answers(word)).length));
  return [counts.every((n) => n === 1), words.map((w, i) => `${w}=${counts[i]}`).join(" ")];
};
const page = "/api/shared/terminals/mira";

if (phase === "crew") {
  const set = await save(owner, "shared/crew", (v) => {
    const captain = v.members?.find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
    return { ...v, locale: "en", machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }, { id: node, name: "Node", platform: "Linux", online: true, ownerId: captain.id }],
      subscriptions: [{ id: "s-node", name: "Claude", provider: "Claude", ownerId: captain.id, machineId: node, profileId: profile, enabled: true }],
      members: [captain, { id: "mira", name: "Mira", kind: "agent", role: "First officer", machineId: node, subscriptionId: "s-node" }] };
  });
  point("the stand is set up", set.status === 200, see(set));
}
if (phase === "letter") point("a letter to an agent of the joined computer is answered", await ask("ALPHA"), await why());
if (phase === "page") {
  const opened = await owner("POST", page + "/view", { cols: 100, rows: 30 });
  const view = opened.value?.view;
  let after = 0, screen = "";
  const look = async () => {
    const seen = await owner("GET", `${page}/view/${view}?after=${after}&wait=1000`);
    after = seen.value?.n ?? after;
    screen += seen.value?.data ?? "";
  };
  const text = () => screen.replace(/\x1b\[\d*C/g, " ").replace(/\x1b\[[0-9;?<>]*[a-zA-Z]|\x1b\][^\x07]*\x07|\x1b[=>78]/g, "");
  const sees = (word) => until(30, async () => { await look(); return text().includes(word); });
  point("its terminal page shows the agent at the letter", view && (await sees("index.jsonl")), see(opened) + text().slice(-400));
  const sized = await owner("POST", `${page}/view/${view}/size`, { cols: 90, rows: 28 });
  const typed = await owner("POST", `${page}/view/${view}/keys`, { keys: "quill" });
  point("the page takes a size and keys, and shows what was typed", sized.status === 200 && typed.status === 200 && (await sees("quill")), see(sized) + see(typed) + text().slice(-400));
  await owner("POST", `${page}/view/${view}/keys`, { keys: "\x7f".repeat(5) });
  const about = await owner("GET", page);
  point("its state is told", ["at_rest", "at_work"].includes(about.value?.state), see(about));
  await owner("DELETE", `${page}/view/${view}`);
}
if (phase === "file") {
  const told = await ask("CARGO");
  const held = () => fs.readdirSync("/data", { recursive: true, withFileTypes: true }).filter((f) => f.isFile() && !f.parentPath.includes("aicore"))
    .filter((f) => fs.readFileSync(`${f.parentPath}/${f.name}`).toString() === "cargo-3052\n").length;
  point("a file she hands in by a tool of the ship comes from her computer, once", told && held() === 1, `${told} / ${held()}`);
}
if (phase === "restarted") {
  const got = await ask("BRAVO");
  const [ok, seen] = await once("ALPHA", "BRAVO");
  point("after a restart of the ship the next letter is answered and none is answered twice", got && ok, seen);
}
if (phase === "computer") {
  const got = await ask("ECHO5");
  const [ok, seen] = await once("ALPHA", "BRAVO", "ECHO5");
  point("after a restart of the computer the next letter is answered and none is answered twice", got && ok, seen + " " + (await why()));
}
if (phase === "away") {
  await send(owner, "mira", "CHARLIE");
  const said = await until(200, why);
  point("a computer that is away: the letter waits and says why", said === "away", said);
}
if (phase === "back") {
  await answered("CHARLIE", 200);
  await sleep(5);
  const [ok, seen] = await once("CHARLIE");
  point("back again it gets the letter once, without anybody sending it anew", ok, seen);
}
if (phase === "pause") {
  const control = async () => (await owner("GET", "/api/shared/control")).value;
  await owner("POST", "/api/shared/control/pause", { generation: (await control()).generation });
  const sent = await send(owner, "mira", "DELTA");
  const said = await until(30, why);
  await sleep(5);
  const early = (await answers("DELTA")).length;
  point("while the ship is paused a letter is taken and says why it waits", sent.status === 201 && said === "paused" && early === 0, `${see(sent)} ${said} ${early}`);
  await owner("POST", "/api/shared/control/resume", { generation: (await control()).generation });
  point("after the pause it goes in", await answered("DELTA"), await why());
}
if (phase === "key") {
  // A key or a local model is added for that computer from the ship's page: the key goes to the core there.
  const added = await owner("POST", `/api/shared/machines/${node}/providers/profiles`, { action: "add", kind: "local_model", name: "Stub", protocol: "openai", baseUrl: "http://walk-node:8766/v1", model: "stub-1", key: "" });
  const listed = await owner("GET", `/api/shared/machines/${node}/providers/profiles`);
  const key = listed.value?.profiles?.find((p) => p.name === "Stub")?.id;
  const set = await save(owner, "shared/crew", (v) => ({ ...v,
    subscriptions: [...v.subscriptions, { id: "s-key", name: "Stub", provider: "Local model", ownerId: v.subscriptions[0].ownerId, machineId: node, profileId: key, enabled: true }],
    members: [...v.members, { id: "noor", name: "Noor", kind: "agent", role: "Developer", machineId: node, subscriptionId: "s-key" }] }));
  const sent = await send(owner, "noor", "KEYED");
  const got = await until(180, async () => (await letters(owner, "noor")).some((l) => l.from.id === "noor" && l.text.includes("done: KEYED")));
  const why = (await owner("GET", "/api/shared/inbox/summary")).value.why?.noor?.why;
  point("an agent on a key added for that computer from the ship's page answers a letter", key && set.status === 200 && sent.status === 201 && got, `${see(added)} ${key} ${see(sent)} ${why}`);
}
if (phase === "task") {
  // A task of the board is done in a copy on that computer, and "done" brings its commit to the ship.
  const added = await save(owner, "shared/assignments", (v) => ({ scope: "walk", subgoals: [], ...v,
    items: [...(v.items ?? []), { id: "t-node", title: "Add a file", detail: "one file", status: "pending", ownerIds: ["noor"] }] }));
  const card = async () => (await records(owner))["shared/assignments"].value.items.find((i) => i.id === "t-node");
  await until(90, async () => (await card())?.sent);
  // The folder is the one her letter names; `cop[y]` keeps this command from finding itself.
  const done = await tell(owner, "noor", "sh cd \"$(grep -rhoa 'folder of your cop[y]: /[^\"\\\\]*' /data/aicore | tail -1 | sed 's/.*: //')\" && echo walk >walk.txt && git add walk.txt && git -c user.name=walk -c user.email=walk@example.com commit -qm walk && echo committed");
  const handed = await call(owner, "noor", "board_change", { change: [{ id: "t-node", status: "done", result: "walk.txt" }] });
  const took = await card();
  point("a task of an agent there is done in its copy there, and its commit is taken by the ship", added.status === 200 && done.includes("committed") && took?.handIn?.outcome === "taken", `${done} | ${handed} | ${JSON.stringify(took)}`);
}
// Mira on the ship's own computer, on a sign-in of its own there; or back on the joined one.
const seat = (subscription) => save(owner, "shared/crew", (v) => {
  const others = v.subscriptions.filter((s) => s.id !== "s-ship");
  const here = { id: "s-ship", name: "Claude here", provider: "Claude", ownerId: v.subscriptions[0].ownerId, machineId: "local", profileId: home, enabled: true };
  return { ...v, subscriptions: [...others, here],
    members: v.members.map((m) => (m.id === "mira" ? { ...m, machineId: subscription === "s-ship" ? "local" : node, subscriptionId: subscription } : m)) };
});
if (phase === "midturn") {
  await send(owner, "mira", "SLOW");
  const busy = await until(60, async () => (await owner("GET", "/api/shared/inbox/summary")).value.atWork?.includes("mira"));
  // Waits in the queue of the computer she is leaving.
  await send(owner, "mira", "QUEUED");
  await sleep(5);
  const set = await seat("s-ship");
  const got = await answered("SLOW", 200);
  const next = got && (await ask("SETTLED"));
  await sleep(70);
  const [ok, seen] = await once("SLOW", "QUEUED", "SETTLED");
  point("moved in the middle of a turn, she ends it where she was and answers once; the next letter is answered at the ship", busy && set.status === 200 && next && ok, `${busy} ${see(set)} ${seen} ${await why()}`);
}
if (phase === "return") {
  const set = await seat("s-node");
  point("moved back, she answers at the joined computer", set.status === 200 && (await ask("AGAIN")), `${see(set)} ${await why()}`);
}
if (phase === "moving") {
  // Sent while her computer is away, then she is moved to the ship's own: the letter goes in there.
  await send(owner, "mira", "MOVING");
  const said = await until(200, why);
  const set = await seat("s-ship");
  const got = await answered("MOVING");
  point("moved while her computer is away, she gets the letter at the ship and answers it by the ship's tools", said === "away" && set.status === 200 && got, `${said} ${see(set)} ${await why()}`);
}
if (phase === "moved") {
  const got = await ask("LATER");
  // A computer that was away is heard again, and the round calls her off there.
  await sleep(90);
  const [ok, seen] = await once("MOVING", "LATER");
  point("with her old computer back no letter is answered twice", got && ok, seen);
}
if (phase === "leftdone") {
  // "done" of the last turn at the computer the agent has left: the work is taken from there.
  const card = async () => (await records(owner))["shared/assignments"].value.items.find((i) => i.id === "t-left");
  const added = await save(owner, "shared/assignments", (v) => ({ ...v,
    items: [...v.items, { id: "t-left", title: "Add another file", detail: "one file", status: "pending", ownerIds: ["noor"] }] }));
  const sent = await until(90, async () => (await card())?.sent);
  await sleep(10);
  // One command does both: commit in the copy her letter names, then "done" by the ship's tool; `cop[y]` keeps it from finding itself.
  await send(owner, "noor", String.raw`sh sleep 40; cd "$(grep -rhoa 'folder of your cop[y]: /[^"\\]*t-left/cop[y]' /data/aicore | tail -1 | sed 's/.*: //')" && echo left >left.txt && git add left.txt && git -c user.name=walk -c user.email=walk@example.com commit -qm left && r=$(printf '%s' '{"query":"board_change"}' | aicore-tool search | grep -o '"revision": *[0-9]*' | head -1 | grep -o '[0-9]*$') && printf '%s' '{"revision":'$r',"steps":[{"call_id":"walk-leftdone","name":"board_change","args":{"change":[{"id":"t-left","status":"done","result":"left.txt"}]}}]}' | aicore-tool execute`);
  const busy = await until(30, async () => (await owner("GET", "/api/shared/inbox/summary")).value.atWork?.includes("noor"));
  const moved = await save(owner, "shared/crew", (v) => ({ ...v,
    members: v.members.map((m) => (m.id === "noor" ? { ...m, machineId: "local", subscriptionId: "s-ship" } : m)) }));
  await until(120, async () => (await card())?.output);
  // The round of each minute calls her off: no letter of the task may follow.
  await sleep(90);
  const took = await card();
  point("moved in a turn on a task, her \"done\" at the computer she left is taken from there and no second letter follows",
    added.status === 200 && moved.status === 200 && busy && took?.sent === sent && took?.output && took?.handIn?.outcome === "taken",
    `${busy} ${see(moved)} ${sent} ${JSON.stringify(took)}`);
}
// F98: the sign-in is carried by the address the page uses; then the page writes its record and takes the old one off.
const carry = (from, to, profileId, last) => owner("POST", "/api/shared/machines/sign-in", { from, to, profileId, last });
const providers = (at) => (at === "local" ? "/api/shared/providers" : `/api/shared/machines/${at}/providers`) + "/profiles";
const kept = async (at, id) => (await owner("GET", providers(at))).value.profiles?.some((p) => p.id === id);
const KEY = "walk-key-7731";
const aboardAs = (id, machineId, subscriptionId) => ({ id, name: id[0].toUpperCase() + id.slice(1), kind: "agent", role: "Developer", machineId, subscriptionId });

if (phase === "stays") {
  const seated = await seat("s-node");
  await save(owner, "shared/crew", (v) => ({ ...v, members: [...v.members, aboardAs("oto", node, "s-node")] }));
  const first = await ask("STAYS1");
  const refused = await carry(node, "local", profile, false);
  const there = await kept(node, profile);
  point("a Claude sign-in another agent still works by is not copied, and stays whole", seated.status === 200 && first && refused.status === 409 && refused.value?.code === "sign-in-stays" && there && (await ask("STAYS2")), `${see(seated)} ${first} ${see(refused)} ${there} ${await why()}`);
  await save(owner, "shared/crew", (v) => ({ ...v, members: v.members.filter((m) => m.id !== "oto") }));
}
if (phase === "carry") {
  const atWork = async () => (await owner("GET", "/api/shared/inbox/summary")).value.atWork?.includes("mira");
  await send(owner, "mira", "SLOW2");
  const busy = await until(60, atWork);
  const early = await carry(node, "local", profile, true);
  const ended = await answered("SLOW2", 200);
  let moved;
  // The page asks again while the turn is not over.
  await until(120, async () => (moved = await carry(node, "local", profile, true)).value?.code !== "busy");
  point("asked in the middle of a turn it says busy, and after the turn the sign-in goes", busy && early.status === 409 && early.value?.code === "busy" && ended && moved.status === 200, `${busy} ${see(early)} ${ended} ${see(moved)}`);
  const id = moved.value?.profileId;
  const set = await save(owner, "shared/crew", (v) => ({ ...v,
    subscriptions: v.subscriptions.map((s) => (s.id === "s-node" ? { ...s, machineId: "local", profileId: id } : s)),
    members: v.members.map((m) => (m.id === "mira" ? { ...m, machineId: "local" } : m)) }));
  const off = await owner("POST", providers(node), { action: "delete", id: profile });
  const got = await ask("CARRIED");
  const [here, left] = [await kept("local", id), await kept(node, profile)];
  point("a Claude sign-in moved with its one agent answers her next letter at the ship and is gone from the computer", set.status === 200 && off.status === 200 && got && here && !left, `${see(set)} ${see(off)} ${here} ${left} ${await why()}`);
}
if (phase === "copy") {
  await owner("POST", providers(node), { action: "add", kind: "local_model", name: "Keyed", protocol: "openai", baseUrl: "http://walk-node:8766/v1", model: "stub-1", key: KEY });
  const key = (await owner("GET", providers(node))).value.profiles?.find((p) => p.name === "Keyed")?.id;
  const copied = await carry(node, "local", key, false);
  const id = copied.value?.profileId;
  const record = (of, machineId, profileId) => ({ id: of, name: "Keyed", provider: "Local model", ownerId: "captain", machineId, profileId, enabled: true, group: "s-there" });
  const set = await save(owner, "shared/crew", (v) => ({ ...v,
    subscriptions: [...v.subscriptions, record("s-there", node, key), record("s-copy", "local", id)],
    members: [...v.members, aboardAs("kai", node, "s-there"), aboardAs("lev", "local", "s-copy")] }));
  const there = await tell(owner, "kai", "THERE");
  const here = await tell(owner, "lev", "HERE");
  point("a key copied while it stays answers on both computers", copied.status === 200 && set.status === 200 && there === "done: THERE" && here === "done: HERE", `${see(copied)} ${see(set)} ${there} | ${here}`);
  // Two agents on one key moved one after another, or a page closed in the middle.
  const again = await carry(node, "local", key, false);
  const still = await tell(owner, "lev", "TWICE");
  point("the same key carried to the same computer again is taken, and the agent on the copy still answers", again.status === 200 && again.value?.profileId === id && still === "done: TWICE", `${see(again)} ${still}`);
  if (copied.status === 200) console.log("profile " + id);
}
if (phase === "offline") {
  const online = async () => (await owner("GET", "/api/shared/machines")).value.machines?.[0]?.online;
  const gone = await until(200, async () => (await online()) === false);
  const refused = await carry("local", node, home, true);
  const still = await kept("local", home);
  point("to a paused computer nothing goes: it says machine-offline, the agent and the sign-in stay", gone && refused.status === 503 && refused.value?.code === "machine-offline" && still && (await ask("STILL")), `${gone} ${see(refused)} ${still} ${await why()}`);
}
if (phase === "out") {
  const out = await owner("POST", "/api/shared/machines/fleet/revoke", { machine: node });
  point("the computer is put out", out.status === 204, see(out));
}
