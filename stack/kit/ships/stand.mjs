// Trial ships for the long runs, on a machine that holds nobody's data: ships made by the installer under the
// names longrun-N, with the stand-in of the core behind their agents, and the letters sent to them.
import { execFile, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { promisify } from "node:util";

export const io = process.env.SHIPS_IO ?? "/io";
export const wait = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));
export const sh = (command, args, options = {}) => execFileSync(command, args, { maxBuffer: 1 << 28, stdio: ["pipe", "pipe", "pipe"], ...options }).toString();
export const docker = (...args) => sh("docker", args);
const run = promisify(execFile);

export const name = (i) => `longrun-${i}`;
export const container = (i) => `hornhoof-${name(i)}`;
export const AGENTS = ["a01", "a02", "a03", "a04", "a05", "a06"];
/** A shell command in the ship's container for its server's process, which is `$p` there. */
export const onServer = (i, command) => docker("exec", container(i), "sh", "-c", `for p in /proc/[0-9]*; do [ "$(cat $p/comm 2>/dev/null)" = app-server ] && ${command}; done; true`);

/** The kit made by build-kit.sh, laid where its installer looks for one it has already unpacked. */
export function unpack(channel) {
  const installer = path.resolve(channel, "hornhoof.sh");
  const sha = /^HH_SHA256='?([0-9a-f]{64})/m.exec(fs.readFileSync(installer, "utf8"))[1];
  const kit = path.join(process.env.HOME, ".local/share/hornhoof-trading/kits", sha);
  if (!fs.existsSync(path.join(kit, ".complete"))) {
    fs.mkdirSync(kit, { recursive: true });
    sh("unzip", ["-q", "-o", path.resolve(channel, "hornhoof.zip"), "-d", kit]);
    fs.writeFileSync(path.join(kit, ".complete"), "");
  }
  return installer;
}

/** One command of the installer for ship `i`, as a person types it. */
export async function installer(script, i, ...args) {
  const env = { ...process.env, HORNHOOF_INSTANCE: name(i), HORNHOOF_NO_OPEN: "1" };
  try {
    const { stdout, stderr } = await run("sh", [script, ...args], { env, maxBuffer: 1 << 26, timeout: 900_000 });
    return { ok: true, text: stdout + stderr };
  } catch (error) {
    return { ok: false, text: String(error.stdout ?? "") + String(error.stderr ?? error.message) };
  }
}

export const address = (i) => `http://127.0.0.1:${/:(\d+)\s*$/m.exec(docker("port", container(i), "8080"))[1]}`;

const sessions = new Map();
export async function session(i) {
  // Kept until a request fails: to ask Docker the address each time would hold the whole driver for a process.
  if (sessions.has(i)) return sessions.get(i);
  const base = address(i);
  const headers = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
  const open = await fetch(`${base}/api/shared/membership/local`, { method: "POST", headers, body: "{}", signal: AbortSignal.timeout(30_000) });
  headers.cookie = (open.headers.getSetCookie?.() ?? []).map((cookie) => cookie.split(";")[0]).join("; ");
  const call = async (method, route, body) => {
    let response;
    try { response = await fetch(base + route, { method, headers, body: body && JSON.stringify(body), signal: AbortSignal.timeout(30_000) }); }
    catch (error) {
      // A ship that started anew may have another address.
      sessions.delete(i);
      throw error;
    }
    const text = await response.text();
    let json = {};
    try { json = JSON.parse(text); } catch { /* A page is no JSON. */ }
    if (response.status === 401 || response.status === 403) sessions.delete(i);
    return { status: response.status, json, text };
  };
  if (open.ok) sessions.set(i, call);
  return call;
}

export async function restart(i) {
  docker("restart", container(i));
  sessions.delete(i);
  for (let n = 0; n < 60; n++, await wait(2)) {
    try { if ((await fetch(`${address(i)}/api/health`, { signal: AbortSignal.timeout(3000) })).ok) return; } catch { /* Not yet. */ }
  }
  throw new Error(`${name(i)} did not come back`);
}

/** What a local-model sign-in needs of its server, on each ship's own network under the name `model`. */
export function startModel(ships) {
  const model = path.resolve(import.meta.dirname, "../walks/model.mjs");
  // Not the ship's image: a container of the stand's on it would keep the image after every ship has left it.
  const image = "node:22-bookworm-slim";
  try { docker("rm", "-f", "hornhoof-longrun-model"); } catch { /* None yet. */ }
  docker("run", "-d", "--name", "hornhoof-longrun-model", "--restart", "unless-stopped", "--memory", "150m", "-v", `${model}:/model.mjs:ro`, "--entrypoint", "node", image, "/model.mjs");
  for (const i of ships) docker("network", "connect", "--alias", "model", `${container(i)}-network`, "hornhoof-longrun-model");
}

export async function patch(call, key, change) {
  const now = (await call("GET", "/api/project")).json.records?.[key];
  const answer = await call("POST", "/api/project", { [key]: { revision: now?.revision ?? 0, value: change(now?.value ?? {}) } });
  if (answer.status > 299) throw new Error(`${key}: ${answer.status} ${answer.text.slice(0, 300)}`);
}

/** The owner of ship `i`, a local-model sign-in and the agents `ids` on it; the first is the first officer. */
export async function seed(i, ids = AGENTS) {
  await (await session(i))("POST", "/api/shared/membership/setup", { name: "Owner", email: "owner@example.com", password: "stand-password" });
  // The door of this computer now leads to that owner: a session begun before the setup has nobody in it.
  sessions.delete(i);
  const call = await session(i);
  const added = await call("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stand-in", protocol: "openai", baseUrl: "http://model:8765/v1", model: "stub-1", key: "" });
  const agents = ids.map((id, n) => ({ id, name: `Agent ${id}`, role: n ? "Engineer" : "First officer", kind: "agent", machineId: "local", subscriptionId: "s" }));
  await patch(call, "shared/crew", (old) => ({ ...old, locale: "en", machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
    subscriptions: [{ id: "s", name: "Stand-in", provider: "Local model", ownerId: "captain", machineId: "local", profileId: added.json.active, enabled: true }],
    members: [{ id: "captain", name: "Owner", role: "Owner", kind: "human" }, ...agents] }));
  return call;
}

/** The captain's letters, as they were sent. */
export const sent = [];
export async function letter(i, agent) {
  const token = `L#${i}${String(sent.length).padStart(5, "0")}`;
  const one = { ship: i, agent, token, status: 0, at: Date.now() };
  sent.push(one);
  try {
    const answer = await (await session(i))("POST", "/api/shared/inbox/send", { id: `p${Date.now()}-${sent.length}`, to: [agent], text: `${token}. Do your piece of work.` });
    one.status = answer.status;
    if (answer.status === 201) one.at = answer.json.letter.at;
    else one.why = answer.text.slice(0, 200);
  } catch (error) {
    one.why = String(error.cause?.code ?? error.message);
  }
}

export const refused = () => sent.filter((s) => s.status !== 201);

/** Letters that a ship took and whose agent has not answered in the chat. */
export async function unanswered(ship) {
  const own = sent.filter((s) => s.ship === ship && s.status === 201 && !s.answered);
  try {
    const call = await session(ship);
    const answers = new Set();
    for (let after = Math.min(...own.map((s) => s.at)), more = own.length > 0; more; ) {
      const page = (await call("GET", `/api/shared/inbox/letters?after=${after}`)).json;
      for (const l of page.letters ?? []) if (l.from.kind === "agent") answers.add(/done: (L#\d+)/.exec(l.text)?.[1]);
      after = page.letters?.at(-1)?.at;
      more = page.more;
    }
    for (const one of own) one.answered = answers.has(one.token);
  } catch { /* A ship that is away has answered nothing. */ }
  return own.filter((s) => !s.answered).map((s) => s.token);
}

/** A letter each `every` seconds to every ship, agent after agent. */
export async function drive(ships, seconds, every = 3) {
  const until = Date.now() + seconds * 1000;
  for (let n = 0; Date.now() < until; n++) {
    await letter(ships[n % ships.length], AGENTS[Math.floor(n / ships.length) % AGENTS.length]);
    await wait(every / ships.length);
  }
}

export async function drain(ships, seconds) {
  const start = Date.now();
  let left = [];
  do {
    await wait(5);
    left = [];
    for (const i of ships) left.push((await unanswered(i)).length);
  } while (left.some(Boolean) && Date.now() - start < seconds * 1000);
  return { seconds: Math.round((Date.now() - start) / 1000), left };
}
