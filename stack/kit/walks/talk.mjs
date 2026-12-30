// Shared by the walks' steps, inside the ship: a person at the page, and a look at what an agent was given. An agent
// does what a letter tells it in `call <function> <json>` and answers with what came (the model of model.mjs).
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";

export const base = "http://127.0.0.1:8080";
export const sleep = (s) => new Promise((done) => setTimeout(done, s * 1000));
export const point = (name, ok, seen = "") => console.log((ok ? "PASS " : "FAIL ") + name + (ok ? "" : " :: " + String(seen).slice(0, 500)));
export const see = (r) => r.status + " " + JSON.stringify(r.value);

export function person(cookie) {
  const h = { origin: base, "x-hornhoof": "bridge", ...(cookie ? { cookie } : {}) };
  const call = async (method, path, body, headers = {}) => {
    const json = body && !Buffer.isBuffer(body);
    // A request that never answers is one red point, not the end of the steps after it.
    const r = await fetch(base + path, { method, signal: AbortSignal.timeout(60000), headers: { ...h, ...(json ? { "content-type": "application/json" } : {}), ...headers }, body: json ? JSON.stringify(body) : body })
      .catch((e) => ({ status: 0, headers: new Headers(), arrayBuffer: async () => Buffer.from(e.name + " " + method + " " + path) }));
    const set = (r.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
    if (set) h.cookie = set;
    const bytes = Buffer.from(await r.arrayBuffer());
    let value; try { value = JSON.parse(bytes.toString()); } catch { value = bytes.toString().slice(0, 300); }
    return { status: r.status, value, type: r.headers.get("content-type"), bytes };
  };
  call.cookie = () => h.cookie;
  return call;
}
export async function captain() {
  const owner = person();
  await owner("POST", "/api/shared/membership/local", {});
  return owner;
}
export const records = async (owner) => (await owner("GET", "/api/project")).value.records ?? {};
export async function save(owner, name, change) {
  let said;
  // The server writes these too: a write on a stale revision is tried again.
  for (let i = 0; i < 5; i++) {
    const now = (await records(owner))[name];
    said = await owner("POST", "/api/project", { [name]: { revision: now?.revision ?? 0, value: change(now?.value ?? {}) } });
    if (said.status === 200) break;
    await sleep(0.5);
  }
  return said;
}

/** A local-model sign-in of this computer at the model of the walks, and agents on it. */
export async function aboard(owner, names) {
  const added = await owner("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stub", protocol: "openai", baseUrl: `http://${process.env.HORNHOOF_INSTANCE}:8765/v1`, model: "stub-1", key: "" });
  const profile = added.value?.active;
  const agent = (name) => ({ id: name.toLowerCase(), name, kind: "agent", role: name === "Mira" ? "First officer" : "Developer", machineId: "local", subscriptionId: "s-stub" });
  const set = await save(owner, "shared/crew", (v) => {
    const people = v.members?.filter((m) => m.kind === "human") ?? [];
    const captain = people.length ? people : [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }];
    return { ...v, locale: "en", machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
      subscriptions: [{ id: "s-stub", name: "Stub", provider: "Local model", ownerId: captain[0].id, machineId: "local", profileId: profile, enabled: true }],
      members: [...captain, ...names.map(agent)] };
  });
  point("the stand is set up", added.status === 200 && set.status === 200, see(added) + see(set));
  return profile;
}

/** A Claude subscription of this computer, signed in as `letter/claude.sh` plays it: its profile. */
export async function signedIn(owner) {
  const added = await owner("POST", "/api/shared/providers/profiles", { action: "add", kind: "claude", name: "Claude" });
  const profile = added.value?.active;
  if (!profile) return point("the subscription is added", false, see(added));
  const ticket = { expectedProfile: profile, attempt: "walk-letter-attempt" };
  let login = await owner("POST", "/api/shared/providers/login", ticket);
  await until(60, async () => {
    if (login.value?.status === "fetching") login = await owner("POST", "/api/shared/providers/login", ticket);
    else if (login.value?.status === "waiting") login = await owner("POST", "/api/shared/providers/login/check", ticket);
    return !["fetching", "waiting"].includes(login.value?.status);
  });
  const signed = login.value?.status === "connected";
  point("the subscription is signed in", signed, see(login));
  return signed ? profile : undefined;
}

export const letters = async (who, talk) => (await who("GET", `/api/shared/inbox/letters?with=${encodeURIComponent(talk)}`)).value.letters ?? [];
export const send = (who, to, text, id) => who("POST", "/api/shared/inbox/send", { to: [to], text, ...(id ? { id } : {}) });
export async function until(seconds, check) {
  for (let left = seconds * 2; left > 0; left--, await sleep(0.5)) {
    const found = await check();
    if (found) return found;
  }
}
/** A letter to an agent and the words of the next letter it writes; empty where none came. */
export async function ask(who, agent, text, seconds = 180) {
  const before = new Set((await letters(who, agent)).map((l) => l.id));
  const sent = await send(who, agent, text);
  if (sent.status !== 201) return "not sent: " + see(sent);
  const got = await until(seconds, async () => (await letters(who, agent)).find((l) => l.from.id === agent && !before.has(l.id)));
  return got?.text ?? "";
}
export const call = (who, agent, name, input = {}) => ask(who, agent, `call ${name} ${JSON.stringify(input)}`);

/** The turns of this computer's agent, each with the letters that its typed line named. */
export function given(agent) {
  const mine = `/${createHash("sha256").update(agent).digest("hex")}/inbox/`;
  const all = existsSync("/data/given.jsonl") ? readFileSync("/data/given.jsonl", "utf8").split("\n").filter(Boolean) : [];
  return all.map((line) => JSON.parse(line)).filter((turn) => turn.path.includes(mine));
}
export const named = (agent, words) => JSON.stringify(given(agent)).includes(words);
