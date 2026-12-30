// Ten ships with real models at work on Hornhoof, on another computer reached over ssh; this one only drives them.
// Usage: node living.mjs up N | repo N | work N | look | collect N | down N, and `keys` which keys.sh feeds by stdin.
// LOAD_HOST is that computer (user@host), LOAD_VERSION the release to install and whose branch the crews work on,
// LOAD_BACKLOG the file of tasks; `collect` puts the work into results/ beside it. Nothing here touches a container that is not hornhoof-load-*.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import net from "node:net";

const env = process.env;
const needed = (key) => {
  if (!env[key]) throw new Error(`set ${key}`);
  return env[key];
};
const HOST = needed("LOAD_HOST");
const REPOSITORY = "https://github.com/Invariant0x/hornhoof";
// Where shared/task-copies keeps the ship's own repository and the copies of the tasks: whatever stands in ROOT is
// found by every copy under it, so one node_modules serves them all.
const ROOT = "/data/task-copies/git";
const MIRROR = `${ROOT}/mirrors/ship/own.git`;
// Processor %, memory % and disk GB, as the installer takes them.
const LIMITS = "100 20 20";
const AGENTS = 20;

// Every `docker` here, those of stand.mjs too, is the other computer's: a `docker` of our own stands first in PATH.
const remote = (words) => `PATH=/opt/homebrew/bin:/usr/local/bin:$PATH ${words}`;
const SSH = ["-o", "BatchMode=yes", HOST];
const shim = fs.mkdtempSync(path.join(os.tmpdir(), "load-"));
fs.writeFileSync(path.join(shim, "docker"), `#!/bin/sh
words=
for word; do words="$words '$(printf %s "$word" | sed "s/'/'\\\\\\\\''/g")'"; done
exec ssh ${SSH.join(" ")} "${remote("docker").replace("$PATH", "\\$PATH")} $words"
`, { mode: 0o755 });
env.PATH = `${shim}:${env.PATH}`;
env.SHIPS_NAME = "load";
const { address, container, docker, forget, name, page, patch, probe, session, wait } = await import("./stand.mjs");

const tunnels = [];
const bye = () => { for (const tunnel of tunnels) tunnel.kill(); fs.rmSync(shim, { recursive: true, force: true }); };
process.on("exit", bye);
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(1));

/** A script of the other computer's shell. */
const over = (script, options = {}) => execFileSync("ssh", [...SSH, remote("sh -s")], { input: script, maxBuffer: 1 << 28, stdio: ["pipe", "pipe", "inherit"], ...options }).toString();
const inShip = (i, script) => docker("exec", container(i), "sh", "-ec", script);
const ships = () => docker("ps", "--format", "{{.Names}}").split("\n").map((one) => /^hornhoof-load-(\d+)$/.exec(one)?.[1]).filter(Boolean).map(Number).sort((a, b) => a - b);
const number = (text) => {
  const i = Number(text);
  if (!Number.isInteger(i) || i < 1 || i > 10) throw new Error("the number of a ship is 1 to 10");
  return i;
};

/** Ship `i` answers on this computer at the address it has on its own, and its owner's session. */
async function open(i) {
  const port = Number(new URL(address(i)).port);
  tunnels.push(spawn("ssh", [...SSH.slice(0, -1), "-N", "-o", "ExitOnForwardFailure=yes", "-L", `127.0.0.1:${port}:127.0.0.1:${port}`, HOST], { stdio: "ignore" }));
  for (let n = 0; n < 50; n++, await wait(0.2)) {
    const there = await new Promise((done) => { const socket = net.connect(port, "127.0.0.1", () => { socket.end(); done(true); }).on("error", () => done(false)); });
    if (there) return session(i);
  }
  throw new Error(`no way to ${name(i)}`);
}
const records = async (call) => Object.fromEntries(Object.entries((await call("GET", "/api/project")).json.records ?? {}).map(([key, record]) => [key, record.value]));

const NAMES = ["Ada", "Boris", "Clara", "Dmitri", "Elena", "Farid", "Greta", "Hugo", "Irene", "Jonas", "Kira", "Leon", "Mira", "Nils", "Olga", "Pavel", "Rita", "Stepan", "Tamara", "Viktor"];
// By the theme of the ship in the backlog, in its order.
const ROLES = [
  ["Task board engineer", "Interface engineer", "Performance engineer", "Tester"],
  ["Onboarding engineer", "Interface engineer", "Copywriter", "Tester"],
  ["Chat engineer", "Files engineer", "Interface engineer", "Tester"],
  ["Slack engineer", "Telegram engineer", "Integration engineer", "Tester"],
  ["Subscriptions engineer", "Terminal engineer", "Integration engineer", "Tester"],
  ["Computers engineer", "Repository engineer", "Infrastructure engineer", "Tester"],
  ["Settings engineer", "Security engineer", "Phones engineer", "Tester"],
  ["Bridge engineer", "Radio engineer", "Interface engineer", "Tester"],
  ["Yard engineer", "Scene engineer", "Game designer", "Tester"],
  ["Shell engineer", "Design system engineer", "Accessibility engineer", "Tester"],
];
const id = (n) => `a${String(n + 1).padStart(2, "0")}`;
/** The two of a ship who may sit on OpenRouter, which is paid by the token: they are given light tasks only. */
const PAID = [id(18), id(19)];

const release = () => {
  if (!/^\d+\.\d+\.\d+$/.test(env.LOAD_VERSION ?? "")) throw new Error("name the release: LOAD_VERSION=2.1.4");
  return env.LOAD_VERSION;
};

async function up(i) {
  const version = release();
  console.log(over(`set -e
mkdir -p $HOME/hornhoof-load-files && cd $HOME/hornhoof-load-files
curl -fsSL -o hornhoof-${version}.sh https://github.com/Invariant0x/hornhoof/releases/download/v${version}/hornhoof-${version}-macos-arm64.sh
HORNHOOF_INSTANCE=${name(i)} HORNHOOF_NO_OPEN=1 sh hornhoof-${version}.sh install ${LIMITS} 2>&1 </dev/null
`).split("\n").slice(-8).join("\n"));
  await (await open(i))("POST", "/api/shared/membership/setup", { name: "Owner", email: "owner@example.com" });
  forget(i);
  const call = await session(i);
  // A newer release would restart the ship in the middle of the trial: it is taken when the driver asks.
  await call("POST", "/api/shared/settings/update", { auto: false });
  const roles = ROLES[i - 1];
  const agents = Array.from({ length: AGENTS }, (_, n) => ({ id: id(n), name: NAMES[n], role: n ? roles[(n - 1) % roles.length] : "First officer", kind: "agent", machineId: "local" }));
  await patch(call, "shared/crew", (old) => ({ ...old, locale: "en", gameMode: i % 2 === 1, machines: [{ id: "local", name: os.hostname(), platform: "Linux", online: true }], subscriptions: old.subscriptions ?? [],
    members: [{ id: "captain", name: "Owner", role: "Owner", kind: "human" }, ...agents] }));
  repo(i);
  console.log(`${name(i)}: ${address(i)} on ${HOST}, game mode ${i % 2 ? "on" : "off"}, ${AGENTS} agents, the repository is in`);
}

/** The branch of the release into the ship's own repository, and its packages beside every copy of a task. */
function repo(i) {
  // The test's own preparation: the product takes no public repository without a key, so the branch is fetched
  // straight into the ship's own repository, which has no remote: nothing a ship does leaves it.
  inShip(i, `mkdir -p ${path.posix.dirname(MIRROR)}
git init -q --bare ${MIRROR}
git -C ${MIRROR} fetch -q ${REPOSITORY} +release/v${release()}:refs/heads/main
git -C ${MIRROR} symbolic-ref HEAD refs/heads/main
export HOME=/data/load
mkdir -p $HOME
# What an earlier laying left goes: it was made read-only.
[ ! -e ${ROOT}/node_modules ] || chmod -R u+w ${ROOT}/node_modules
rm -rf ${ROOT}/node_modules $HOME/checkout
git clone -q ${MIRROR} $HOME/checkout
cd $HOME/checkout
npm ci --no-audit --no-fund --cache $HOME/npm >$HOME/npm.log 2>&1
mv node_modules ${ROOT}/node_modules
chmod -R a-w ${ROOT}/node_modules
rm -rf $HOME/npm $HOME/checkout`);
}

/** The keys, one a line on stdin: GLM, OpenRouter and the model of the latter. No word of this function names one. */
async function keys() {
  const [glm, router, model] = fs.readFileSync(0, "utf8").split("\n").map((line) => line.trim());
  const wanted = [
    glm && { id: "glm", provider: "GLM", add: { kind: "glm", name: "GLM", key: glm } },
    router && { id: "openrouter", provider: "API", add: { kind: "custom_api", name: "OpenRouter", protocol: "openai", baseUrl: "https://openrouter.ai/api/v1", model, key: router } },
  ].filter(Boolean);
  // A trial of this path with a made-up word: the ship is pointed at a stand-in model, no provider hears of it.
  if (env.LOAD_STANDIN) for (const one of wanted) one.add = { kind: "local_model", name: one.add.name, protocol: "openai", baseUrl: env.LOAD_STANDIN, model: "stub-1", key: one.add.key };
  if (!wanted.length) return console.log("no key was given: nothing changed");
  for (const i of ships()) {
    const call = await open(i);
    const signed = [];
    for (const one of wanted) {
      const answer = await call("POST", "/api/shared/providers/profiles", { action: "add", ...one.add });
      // Only the server's own fixed words are shown: never what was sent.
      if (answer.status > 299 || !answer.json.active) console.log(`${name(i)}: ${one.id} was not taken (${answer.status}) ${String(answer.json.error ?? "").replaceAll(one.add.key, "***")}`);
      else signed.push({ id: one.id, name: one.add.name, provider: one.provider, ownerId: "captain", machineId: "local", profileId: answer.json.active, enabled: true });
    }
    if (!signed.length) continue;
    await patch(call, "shared/crew", (old) => {
      const subscriptions = [...(old.subscriptions ?? []).filter((s) => !signed.some((one) => one.id === s.id)), ...signed];
      const has = (which) => subscriptions.some((s) => s.id === which);
      const of = (member) => (PAID.includes(member.id) && has("openrouter") ? "openrouter" : has("glm") ? "glm" : undefined);
      return { ...old, subscriptions, members: old.members.map((m) => (m.kind === "agent" && of(m) ? { ...m, subscriptionId: of(m) } : m)) };
    });
    console.log(`${name(i)}: signed in to ${signed.map((s) => s.name).join(" and ")}`);
  }
}

/** The tasks of ship `i` of the backlog onto its board, each to one agent, as the captain's page saves them. */
async function work(i) {
  const tasks = JSON.parse(fs.readFileSync(needed("LOAD_BACKLOG"), "utf8")).find((ship) => ship.ship === i).tasks.filter((task) => task.language !== "rust");
  const paid = tasks.filter((task) => task.size === "light").slice(0, PAID.length);
  // The first officer is given none: the results come to them.
  const others = Array.from({ length: AGENTS - 1 - PAID.length }, (_, n) => id(n + 1));
  let next = 0;
  const items = tasks.map((task) => ({ id: task.id, title: task.title, detail: `${task.detail}\nFiles: ${(task.files ?? []).join(", ")}`,
    acceptanceCriteria: task.done, ownerIds: [paid.includes(task) ? PAID[paid.indexOf(task)] : others[next++ % others.length]], status: "pending" }));
  const call = await open(i);
  await patch(call, "shared/assignments", (old) => ({ ...old, scope: old.scope || "Hornhoof", subgoals: old.subgoals ?? [],
    items: [...(old.items ?? []), ...items.filter((item) => !old.items?.some((had) => had.id === item.id))] }));
  console.log(`${name(i)}: ${items.length} tasks on the board`);
}

const count = (list) => Object.entries(list.reduce((all, one) => ({ ...all, [one]: (all[one] ?? 0) + 1 }), {})).map(([word, n]) => `${word} ${n}`).join(", ");

async function look() {
  const rows = [];
  for (const i of ships()) {
    const call = await open(i);
    const [ship, ms, board, crew] = [await probe(i), await page(i), (await records(call))["shared/assignments"]?.items ?? [], (await records(call))["shared/crew"]?.members ?? []];
    const agents = [];
    for (const member of crew.filter((m) => m.kind === "agent")) agents.push((await call("GET", `/api/shared/terminals/${member.id}`)).json);
    const state = (task) => (task.status === "done" ? "done" : task.status === "blocked" ? "failed" : task.output ? "handed in" : task.status === "active" ? "in work" : "waiting");
    rows.push([name(i), `${ship.memory} MB`, `${ship.parts.programs.count} (${ship.parts.programs.rss} MB)`, ship.oomKills, ms, count(board.map(state)),
      count(agents.map((a) => a.state)), count(agents.filter((a) => a.why).map((a) => a.why)) || "-", board.filter((t) => t.status === "blocked").map((t) => `${t.id}: ${t.reason}`).join("; ").slice(0, 200) || "-"]);
  }
  const line = (cells) => `| ${cells.join(" | ")} |`;
  const head = ["ship", "memory", "programs", "killed", "page ms", "tasks", "agents", "what holds agents", "why tasks failed"];
  console.log([line(head), line(head.map(() => "---")), ...rows.map(line)].join("\n"));
  console.log(docker("stats", "--no-stream", "--format", "{{.Name}} {{.MemUsage}} {{.CPUPerc}}"));
}

async function collect(i) {
  const folder = path.join(path.dirname(needed("LOAD_BACKLOG")), "results", String(i));
  fs.mkdirSync(folder, { recursive: true });
  const bundle = fs.openSync(path.join(folder, "branches.bundle"), "w");
  execFileSync("docker", ["exec", container(i), "git", "-C", MIRROR, "bundle", "create", "-q", "-", "--branches"], { stdio: ["ignore", bundle, "inherit"] });
  fs.closeSync(bundle);
  const call = await open(i);
  const said = [];
  for (let after = 0, more = true; more; ) {
    const got = (await call("GET", `/api/shared/inbox/letters?after=${after}`)).json;
    for (const l of got.letters ?? []) if (l.from.kind === "agent") said.push(`## ${l.from.id}, ${new Date(l.at).toISOString()}\n\n${l.text}\n`);
    after = got.letters?.at(-1)?.at;
    more = got.more;
  }
  for (const task of (await records(call))["shared/assignments"]?.items ?? []) {
    said.push(`## Task ${task.id} (${task.status}) ${task.title}\n\n${task.output?.text ?? task.reason ?? ""}\n`);
  }
  fs.writeFileSync(path.join(folder, "answers.md"), said.join("\n"));
  console.log(`${name(i)}: ${folder}`);
}

function down(i) {
  console.log(over(`cd $HOME/hornhoof-load-files
script=$(ls -t hornhoof-*.sh | head -1)
HORNHOOF_INSTANCE=${name(i)} HORNHOOF_NO_OPEN=1 sh $script remove --delete-data --confirm ${name(i)} 2>&1 </dev/null
`).split("\n").slice(-6).join("\n"));
}

const [command, which] = process.argv.slice(2);
const commands = { up: () => up(number(which)), repo: () => repo(number(which)), work: () => work(number(which)), collect: () => collect(number(which)), down: () => down(number(which)), keys, look };
if (!commands[command]) throw new Error("node living.mjs up N | repo N | work N | look | collect N | down N");
await commands[command]();
process.exit(0);
