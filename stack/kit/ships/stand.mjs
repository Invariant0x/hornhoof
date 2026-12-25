// Trial ships for the long runs, on a machine that holds nobody's data: ships made by the installer under the
// names longrun-N, agents on a stand-in model that makes each turn write files and take memory, and the letters
// sent to them. As `node stand.mjs model` this file is that model.
import { execFile, execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { promisify } from "node:util";

export const io = process.env.SHIPS_IO ?? "/io";
export const wait = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));
export const sh = (command, args, options = {}) => execFileSync(command, args, { maxBuffer: 1 << 28, stdio: ["pipe", "pipe", "pipe"], ...options }).toString();
export const docker = (...args) => sh("docker", args);
const run = promisify(execFile);
export const note = (file, record) => fs.appendFileSync(path.join(io, file), JSON.stringify({ t: Date.now(), ...record }) + "\n");
export const notes = (file) => {
  // A line cut off by a full disk is left out: with it the whole file read as empty, and nothing was ever unanswered.
  const read = (line) => { try { return [JSON.parse(line)]; } catch { return []; } };
  try { return fs.readFileSync(path.join(io, file), "utf8").split("\n").filter(Boolean).flatMap(read); } catch { return []; }
};

/** Letter tokens whose turn was asked of the model again: `cut` before its answer had gone out (the ship's rule,
 * else the letter is lost), `finished` after the model had sent the whole answer, which is a turn paid twice. */
export function askedAgain() {
  const turns = new Map();
  for (const t of notes("turns.jsonl")) turns.set(t.token, [...(turns.get(t.token) ?? []), t]);
  const cut = [], finished = [];
  for (const [token, all] of turns) {
    const sent = all.find((t) => t.phase === "sent")?.t;
    if (sent && all.some((t) => t.phase !== "sent" && t.t > sent)) finished.push(token);
    else if (all.filter((t) => t.phase === "asked").length > 1) cut.push(token);
  }
  return { cut, finished };
}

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

/** The model stands on each ship's own network under the name `model`. */
export function startModel(ships) {
  const here = path.resolve(import.meta.dirname);
  // Not the ship's image: a container of the stand's on it would keep the image after every ship has left it.
  const image = "node:22-bookworm-slim";
  try { docker("rm", "-f", "hornhoof-longrun-model"); } catch { /* None yet. */ }
  docker("run", "-d", "--name", "hornhoof-longrun-model", "--restart", "unless-stopped", "--memory", "300m", "--user", "0", "-v", `${here}:/stand:ro`, "-v", `${path.resolve(io)}:/io`, "--entrypoint", "node", image, "/stand/stand.mjs", "model");
  for (const i of ships) docker("network", "connect", "--alias", "model", `${container(i)}-network`, "hornhoof-longrun-model");
}

/** The owner of ship `i` and the profile of its stand-in model. */
export async function owner(i) {
  await (await session(i))("POST", "/api/shared/membership/setup", { name: "Owner", email: "owner@example.com" });
  // The door of this computer now leads to that owner: a session begun before the setup has nobody in it.
  sessions.delete(i);
  const call = await session(i);
  const added = await call("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stand-in", protocol: "openai", baseUrl: `http://model:8765/${i}/v1`, model: "stub-1", key: "stand-key" });
  return { call, profile: added.json.profiles.find((p) => p.kind === "local_model").id };
}

/** An owner, six agents on the stand-in model, and a ship's repository. */
export async function seed(i) {
  const { call, profile } = await owner(i);
  const project = await call("GET", "/api/project");
  const crew = project.json.records?.["shared/crew"];
  const agents = AGENTS.map((id) => ({ id, name: `Agent ${id}`, role: "Engineer", kind: "agent", machineId: "local", subscriptionId: "s" }));
  await call("POST", "/api/project", { "shared/crew": { revision: crew?.revision ?? 0, value: {
    ...crew?.value, locale: "en", machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
    subscriptions: [{ id: "s", name: "Stand-in", provider: "Local model", ownerId: "captain", machineId: "local", profileId: profile, enabled: true }],
    members: [crew?.value?.members?.find((m) => m.kind === "human") ?? { id: "captain", name: "Owner", role: "Owner", kind: "human" }, ...agents],
  } } });
  await call("POST", "/api/shared/welcome/ship", { name: name(i) });
  fs.writeFileSync(path.join(io, `binding-${i}.json`), JSON.stringify({ subscriptionId: "s", machineId: "local", profileId: profile }));
}

let serial = 0;
export async function letter(i, agent) {
  const token = `L#${i}${String(++serial).padStart(5, "0")}`;
  try {
    const call = await session(i);
    const binding = JSON.parse(fs.readFileSync(path.join(io, `binding-${i}.json`)));
    const sent = await call("POST", `/api/shared/inbox/${agent}/send`, { id: `p${Date.now()}${serial}`, text: `${token}. Do your piece of work.`, binding });
    note("sent.jsonl", { ship: i, agent, token, status: sent.status, ...(sent.status > 299 ? { why: sent.text.slice(0, 200) } : {}) });
  } catch (error) {
    note("sent.jsonl", { ship: i, agent, token, status: 0, why: String(error.cause?.code ?? error.message) });
  }
}

/** Keeps every agent of the ships busy: a letter each `every` seconds, until `until`. */
export async function drive(ships, seconds, every = 3) {
  const until = Date.now() + seconds * 1000;
  for (let n = 0; Date.now() < until; n++) {
    await letter(ships[n % ships.length], AGENTS[Math.floor(n / ships.length) % AGENTS.length]);
    await wait(every / ships.length);
  }
}

/** Sent letters of a ship with no answer of the model. */
export function unanswered(ship) {
  const answered = new Set(notes("turns.jsonl").filter((t) => t.phase === "answered").map((t) => t.token));
  return notes("sent.jsonl").filter((s) => s.ship === ship && s.status > 0 && s.status < 300 && !answered.has(s.token));
}

export async function drain(ships, seconds) {
  const start = Date.now();
  while (Date.now() - start < seconds * 1000 && ships.some((i) => unanswered(i).length)) await wait(10);
  return { seconds: Math.round((Date.now() - start) / 1000), left: ships.map((i) => unanswered(i).length) };
}

function work(token) {
  const ctl = (() => { try { return JSON.parse(fs.readFileSync("/io/ctl.json", "utf8")); } catch { return {}; } })();
  const id = token.replace("#", "");
  const lines = [`mkdir -p "$HOME/work" && head -c ${ctl.bytes ?? 200000} /dev/urandom > "$HOME/work/${id}.bin"`];
  if (ctl.hog) lines.push(`/usr/local/bin/node -e 'const held=[];for(let i=0;i<${ctl.hog};i++)held.push(Buffer.alloc(1048576,1));setTimeout(()=>{},${(ctl.hold ?? 20) * 1000})'`);
  return lines.join(" && ");
}

// OpenAI Chat Completions: the first request of a letter asks for one shell command, the next one answers.
function model() {
  const text = (content) => (typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join("\n"));
  http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      let asked = {};
      try { asked = JSON.parse(body || "{}"); } catch { /* A probe with no body. */ }
      if (request.url.endsWith("/models")) return response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ object: "list", data: [{ id: "stub-1", object: "model" }] }));
      const messages = asked.messages ?? [];
      const last = messages.map((m) => m.role).lastIndexOf("user");
      const said = last < 0 ? "" : text(messages[last].content);
      // Letters that came together are one turn. The data line of the context repeats older words.
      const own = said.split("\nUser: ").at(-1).split("\n").filter((line) => !/^(User: )?\{"agent"/.test(line)).join("\n");
      const tokens = [...new Set(own.match(/L#\d+/g) ?? [])];
      const token = tokens.at(-1);
      const ran = messages.slice(last + 1).some((m) => m.role === "tool");
      const call = asked.tools?.length && token && !ran;
      // A colleague's question and its answer carry a Q# number: a planned chain of one. What carries neither number
      // nobody planned (the ship's own notices, loops).
      const question = /Q#\d+/.exec(own)?.[0];
      const colleague = /Ask (Agent a\d\d) one thing/.exec(own)?.[1];
      const further = colleague ? `\n\`\`\`json\n${JSON.stringify({ action: "direct", to: colleague, text: `Q#${Date.now()} one word, please` })}\n\`\`\`` : "";
      const content = call ? null : token ? `Done ${tokens.join(" ")}.${further}` : question ? `Answer to ${question}.` : "OK";
      if (asked.tools?.length && !token && !question) note("other.jsonl", { said: own.slice(0, 160) });
      // What the command said, when it said something: a turn whose program did not run proves nothing.
      const result = ran ? text(messages.findLast((m) => m.role === "tool").content).slice(-300) : "";
      if (asked.tools?.length) for (const one of tokens) note("turns.jsonl", { ...(result ? { result } : {}), ship: +request.url.split("/")[1], token: one, phase: call ? "asked" : "answered", full: /\[The (ship|computer)'s disk is [^\]]*\]/.exec(said)?.[0] });
      const tools = call && [{ index: 0, id: `call_${Date.now()}`, type: "function", function: { name: "bash", arguments: JSON.stringify({ command: work(token), description: "work" }) } }];
      const finish = tools ? "tool_calls" : "stop";
      const base = { id: `c${Date.now()}`, created: Math.floor(Date.now() / 1000), model: "stub-1" };
      const usage = { prompt_tokens: 100, completion_tokens: 20, total_tokens: 120 };
      const message = { role: "assistant", content, ...(tools ? { tool_calls: tools } : {}) };
      // Noted when the final answer has left whole: a turn cut before that is asked again by rule.
      const whole = () => {
        if (!call && asked.tools?.length && !response.destroyed) for (const one of tokens) note("turns.jsonl", { token: one, phase: "sent" });
      };
      if (!asked.stream) return response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ ...base, object: "chat.completion", usage, choices: [{ index: 0, finish_reason: finish, message }] }), whole);
      response.writeHead(200, { "content-type": "text/event-stream" });
      const chunk = (delta, finish_reason, extra = {}) => response.write(`data: ${JSON.stringify({ ...base, object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason }], ...extra })}\n\n`);
      chunk({ ...message, content: content ?? "" }, null);
      chunk({}, finish, { usage });
      response.end("data: [DONE]\n\n", whole);
    });
  }).listen(8765, "0.0.0.0");
}

if (process.argv[2] === "model") model();
