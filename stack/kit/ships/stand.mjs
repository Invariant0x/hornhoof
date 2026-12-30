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
export const run = promisify(execFile);

export const name = (i) => `${process.env.SHIPS_NAME ?? "longrun"}-${i}`;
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
/** After the first owner is set up, what was begun before it has nobody in it. */
export const forget = (i) => sessions.delete(i);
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

export const MODEL = "hornhoof-longrun-model";
/** What a local-model sign-in needs of its server, on each ship's own network under the name `model`. */
export function startModel(ships, memory = "150m") {
  const model = path.resolve(import.meta.dirname, "../walks/model.mjs");
  // Not the ship's image: a container of the stand's on it would keep the image after every ship has left it.
  const image = "node:22-bookworm-slim";
  try { docker("rm", "-f", MODEL); } catch { /* None yet. */ }
  // The model notes what it was given under /data, which the plain image does not have.
  docker("run", "-d", "--name", MODEL, "--restart", "unless-stopped", "--memory", memory, "--tmpfs", "/data", "-v", `${model}:/model.mjs:ro`, "--entrypoint", "node", image, "/model.mjs");
  for (const i of ships) joinModel(i);
}
export const joinModel = (i) => docker("network", "connect", "--alias", "model", `${container(i)}-network`, MODEL);

export async function patch(call, key, change) {
  const now = (await call("GET", "/api/project")).json.records?.[key];
  const answer = await call("POST", "/api/project", { [key]: { revision: now?.revision ?? 0, value: change(now?.value ?? {}) } });
  if (answer.status > 299) throw new Error(`${key}: ${answer.status} ${answer.text.slice(0, 300)}`);
}

/** The owner of ship `i`, a local-model sign-in and the agents `ids` on it; the first is the first officer. */
export async function seed(i, ids = AGENTS) {
  await (await session(i))("POST", "/api/shared/membership/setup", { name: "Owner", email: "owner@example.com" });
  // The door of this computer now leads to that owner: a session begun before the setup has nobody in it.
  sessions.delete(i);
  const call = await session(i);
  // A model container that has only just started may not answer the core yet.
  let added;
  for (let n = 0; n < 15 && !added?.json.active; n++, await wait(2)) added = await call("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stand-in", protocol: "openai", baseUrl: "http://model:8765/v1", model: "stub-1", key: "" });
  if (!added.json.active) throw new Error(`no sign-in: ${added.status} ${added.text.slice(0, 300)}`);
  const agents = ids.map((id, n) => ({ id, name: `Agent ${id}`, role: n ? "Engineer" : "First officer", kind: "agent", machineId: "local", subscriptionId: "s" }));
  await patch(call, "shared/crew", (old) => ({ ...old, locale: "en", machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
    subscriptions: [{ id: "s", name: "Stand-in", provider: "Local model", ownerId: "captain", machineId: "local", profileId: added.json.active, enabled: true }],
    members: [{ id: "captain", name: "Owner", role: "Owner", kind: "human" }, ...agents] }));
  return call;
}

/** The captain's letters, as they were sent. */
export const sent = [];
export async function letter(i, agent, work = "Do your piece of work.") {
  const token = `L#${i}${String(sent.length).padStart(5, "0")}`;
  const one = { ship: i, agent, token, status: 0, at: Date.now() };
  sent.push(one);
  try {
    const answer = await (await session(i))("POST", "/api/shared/inbox/send", { id: `p${Date.now()}-${token.slice(2)}`, to: [agent], text: typeof work === "function" ? work(token) : `${token}. ${work}` });
    one.status = answer.status;
    if (answer.status === 201) one.at = answer.json.letter.at;
    else one.why = answer.text.slice(0, 200);
  } catch (error) {
    one.why = String(error.cause?.code ?? error.message);
  }
  return one;
}

export const refused = () => sent.filter((s) => s.status !== 201);

/** The agents' answers to letters of ship `ship` written after `after`, one for each time it was written. */
export async function answers(ship, after) {
  const call = await session(ship);
  const found = [];
  for (let more = true; more; ) {
    const page = (await call("GET", `/api/shared/inbox/letters?after=${after}`)).json;
    for (const l of page.letters ?? []) {
      const token = l.from.kind === "agent" && /done: (L#\d+)/.exec(l.text)?.[1];
      if (token) found.push({ token, at: l.at });
    }
    after = page.letters?.at(-1)?.at;
    more = page.more;
  }
  return found;
}

/** Letters that a ship took and whose agent has not answered in the chat. */
export async function unanswered(ship) {
  const own = sent.filter((s) => s.ship === ship && s.status === 201 && !s.answered);
  try {
    if (own.length) {
      const done = new Set((await answers(ship, Math.min(...own.map((s) => s.at)))).map((one) => one.token));
      for (const one of own) one.answered = done.has(one.token);
    }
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

/** The time of the page's two requests to ship `i` in milliseconds, -1 when it did not answer. */
export async function page(i) {
  try {
    const call = await session(i);
    const start = Date.now();
    const [project, chat] = [await call("GET", "/api/project"), await call("GET", "/api/shared/inbox/summary")];
    return project.status === 200 && chat.status === 200 ? Date.now() - start : -1;
  } catch {
    return -1;
  }
}

// The journal keeps every line with its time of day; the ring `dmesg` reads keeps only the last of the long reports.
export const kernelKills = () => { try { return sh("sudo", ["-n", "journalctl", "-k", "-b", "-o", "short-precise", "--no-pager"]).split("\n").filter((l) => /out of memory: Killed/i.test(l)); } catch { return ["the kernel's journal is not readable"]; } };
/** MB of memory the computer can still give; not a number where it does not tell (a trial on a Mac). */
export const available = () => (fs.existsSync("/proc/meminfo") ? +/MemAvailable:\s+(\d+)/.exec(fs.readFileSync("/proc/meminfo", "utf8"))[1] >> 10 : NaN);

const mb = (kb) => Math.round(kb / 1024);
// One command in the ship, so that a sample costs it a handful of processes and not one for each it has.
const PROBE = `grep -HE '^(PPid|VmRSS):' /proc/[0-9]*/status 2>/dev/null; grep -H '^Pss:' /proc/[0-9]*/smaps_rollup 2>/dev/null
grep -Ha . /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' ' '; echo
cd /sys/fs/cgroup; echo "memory $(cat memory.current)"; grep -E '^(anon|file) ' memory.stat; grep '^usage_usec' cpu.stat; grep '^oom_kill ' memory.events
echo "data $(du -sk /data 2>/dev/null | cut -f1)"`;

/** Memory, processor time and processes of ship `i`, by part. */
export async function probe(i) {
  const { stdout } = await run("docker", ["exec", container(i), "sh", "-c", PROBE], { maxBuffer: 1 << 26, timeout: 60_000 });
  const processes = {};
  const of = (pid) => (processes[pid] ??= { pid, rss: 0, pss: 0, cmd: "" });
  const numbers = {};
  for (const line of stdout.split("\n")) {
    let found;
    if ((found = /^\/proc\/(\d+)\/status:(PPid|VmRSS):\s+(\d+)/.exec(line))) of(found[1])[found[2] === "PPid" ? "parent" : "rss"] = +found[3];
    else if ((found = /^\/proc\/(\d+)\/smaps_rollup:Pss:\s+(\d+)/.exec(line))) of(found[1]).pss = +found[2];
    else if ((found = /^\/proc\/(\d+)\/cmdline:(.*)/.exec(line))) of(found[1]).cmd ||= found[2];
    else if ((found = /^(\w+) (\d+)$/.exec(line))) numbers[found[1]] = +found[2];
  }
  const agent = (p) => /^\S*\b(opencode|claude|codex)(\s|$)/.test(p.cmd);
  const under = (p) => { for (let up = processes[p.parent]; up; up = processes[up.parent]) if (agent(up)) return true; return false; };
  const kind = (p) => under(p) ? "commands" : agent(p) ? "programs" : /\/aicore\/app-server/.test(p.cmd) ? "core" : /\/app-server(\s|$)/.test(p.cmd) ? "server" : /host\.mjs/.test(p.cmd) ? "world" : "other";
  const parts = Object.fromEntries(["server", "core", "world", "programs", "commands", "other"].map((part) => [part, { count: 0, rss: 0, pss: 0 }]));
  const programs = [];
  for (const p of Object.values(processes)) {
    if (!p.rss) continue;
    const part = kind(p);
    parts[part].count++;
    parts[part].rss += p.rss;
    parts[part].pss += p.pss;
    if (part === "programs") programs.push(p.pid);
  }
  for (const part of Object.values(parts)) [part.rss, part.pss] = [mb(part.rss), mb(part.pss)];
  return { t: Date.now(), parts, programs, memory: Math.round(numbers.memory / 1048576), anon: Math.round(numbers.anon / 1048576), cpu: numbers.usage_usec, oomKills: numbers.oom_kill, data: mb(numbers.data ?? 0) };
}
