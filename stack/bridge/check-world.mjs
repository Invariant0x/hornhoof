// Run against a private graphics distribution and a compiled Hornhoof binary. No production data.
import { strict as assert } from "node:assert";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, symlink } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as wait } from "node:timers/promises";

const [program, kit] = process.argv.slice(2);
if (!program || !kit) throw Error("Provide the app-server executable and a closed ship package");
const root = await mkdtemp(join(tmpdir(), "bridge-world-"));
const path = "/api/directions/ship/routines";
const sockets = new Set();
let child, done, host, headers;

async function until(check, seconds = 14) {
  const end = Date.now() + seconds * 1000;
  do {
    const value = await check();
    if (value) return value;
    await wait(240);
  } while (Date.now() < end);
  throw Error("Timed out waiting for the live ship");
}

// Where the server looks for the world it has downloaded.
const { version } = JSON.parse(await readFile(new URL("../../src/platform/server/src/world.json", import.meta.url)));
await mkdir(join(root, "private/update/world"), { recursive: true });
await symlink(resolve(kit), join(root, "private/update/world", version));

async function start() {
  child = spawn(resolve(program), [], {
    cwd: root,
    stdio: ["ignore", "pipe", "inherit"],
    env: {
      PATH: process.env.PATH,
      HOME: root,
      APP_BIND: "127.0.0.1",
      APP_PORT: "0",
      APP_DATA_DIR: join(root, "data"),
      APP_SYSTEM_DIR: join(root, "system"),
      HORNHOOF_PRIVATE_DIR: join(root, "private"),
    },
  });
  done = once(child, "exit");
  const output = createInterface({ input: child.stdout });
  const lines = output[Symbol.asyncIterator]();
  const first = await lines.next();
  const address = first.value?.match(/http:\/\/127\.0\.0\.1:\d+/)?.[0];
  assert.ok(address, "Expected a private listener");
  host = address;
  headers = { origin: host, "x-hornhoof": "bridge", "content-type": "application/json" };
}

async function stop() {
  for (const s of sockets) s.close();
  if (!child || child.exitCode !== null) return;
  child.kill("SIGTERM");
  const [code] = await done;
  assert.equal(code, 0);
}

async function request(url, body, status = 200) {
  const r = await fetch(host + url, {
    headers,
    method: body ? "POST" : "GET",
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(7000),
  });
  assert.equal(r.status, status, url);
  return r;
}
async function json(url, body) {
  return (await request(url, body)).json();
}
async function signIn(initial) {
  const path = "/api/shared/membership/";
  const response = initial
    ? await request(path + "setup", { name: "Bridge", email: "bridge@example.test", password: "stand-password" })
    : await request(path + "local", {});
  headers.cookie = response.headers.getSetCookie()[0].split(";")[0];
  const current = await until(async () => {
    const s = await json("/api/directions/ship/routines/runtime");
    return s.ready && s;
  });
  assert.equal(current.enabled, true);
  return current.version;
}

async function watch() {
  const s = new WebSocket(host.replace("http:", "ws:") + path + "/scene/live", { headers });
  sockets.add(s);
  s.addEventListener("close", () => sockets.delete(s));
  const hello = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error("No body received")), 6000);
    let frame;
    s.onmessage = ({ data }) => {
      if (typeof data === "string") {
        const value = JSON.parse(data);
        if (value.kind === "hello") frame = value;
      } else if (frame) {
        clearTimeout(timer);
        resolve(frame);
      }
    };
    s.onerror = () => reject(Error("No authenticated viewer"));
    s.onclose = () => {
      clearTimeout(timer);
      reject(Error("Viewer closed before the first picture"));
    };
  });
  return { s, hello };
}
async function picture() {
  const { s, hello } = await watch();
  s.close();
  return hello;
}
async function save(id, update) {
  const before = (await json("/api/project")).records[id];
  return json("/api/project", { [id]: { revision: before?.revision ?? 0, value: update(before?.value ?? {}) } });
}
async function pause(on) {
  const base = "/api/shared/control";
  const { generation } = await json(base);
  const response = await json(base + (on ? "/pause" : "/resume"), { generation });
  assert.equal(response.paused, on);
}

async function run() {
  await start();
  await request(path + "/scene/version.json", undefined, 401);
  const version = await signIn(true);
  assert.equal((await json(path + "/scene/version.json")).version, version);
  await request(path + "/scene/host.mjs", undefined, 404);
  await request(path + "/order", { id: "invalid", steps: [] }, 405);
  const first = await picture();
  assert.deepEqual(first.slow.rooms, [1]);
  // Nobody is aboard uninvited: the owner has no body, the agents come with the roster.
  assert.deepEqual(first.slow.crew, []);
  assert.equal(first.slow.flight.phase, "docked");
  console.log("PASS private package, no classic orders, one pilot cabin");

  const members = [
    { id: "captain", kind: "human", role: "Owner", name: "Captain", machineId: "local" },
    { id: "mira", name: "A", role: "First officer", kind: "agent", avatar: 46 },
    { id: "second", name: "B", role: "Engineer", kind: "agent", avatar: 7 },
  ];
  await save("shared/crew", () => ({
    members,
    locale: "en",
    machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
    subscriptions: [],
  }));
  const roster = await until(async () => {
    const { slow } = await picture();
    return slow.crew.length === 2 && slow.crew;
  });
  assert.equal(roster.filter((m) => m.body === "ivan").length, 0);
  assert.match(roster.find((m) => m.id === "mira").body, /^f/);
  assert.match(roster.find((m) => m.id === "second").body, /^m/);
  assert.ok((await json(path + "/character/mira")).profile.traits);
  const { s } = await watch();
  s.send(JSON.stringify({ kind: "command", id: 3, command: { do: "build", room: 10 } }));
  await until(() => s.readyState === WebSocket.CLOSED);
  assert.deepEqual((await picture()).slow.rooms, [1]);
  console.log("PASS roster, portraits, profile and rejection of unpaid construction");

  // A real order from a private project. Only completed tasks earn materials.
  await save("shared/assignments", () => ({
    scope: "bridge",
    subgoals: [],
    items: [{ id: "inspection", title: "Inspect the bridge", ownerIds: [], detail: "", status: "done" }],
  }));
  const yard = "directions/ship/shipyard";
  // The order the page writes for its first compartment, here for room 10.
  const firstOrder = JSON.parse(await readFile(new URL(
    "../../src/slices/directions/ship/shipyard/contract/first-order.json", import.meta.url)));
  const accepted = await save(yard, () => ({
    ...firstOrder,
    joints: [],
    credits: 0,
    job: { ...firstOrder.job, id: 10, joint: { ...firstOrder.job.joint, id: 10, entry: "10.3", station: 42.25 } },
  }));
  assert.equal(accepted.credits, 0);
  await pause(true);
  const paused = await until(async () => {
    const p = await picture();
    return p.slow.paused && p;
  });
  await wait(500);
  assert.equal((await picture()).tick, paused.tick);
  await stop();
  await start();
  await signIn(false);
  const restored = await picture();
  assert.equal(restored.tick, paused.tick);
  assert.equal(restored.slow.paused, true);
  assert.equal(restored.slow.crew.length, 2);
  console.log("PASS paused restart, body rows and roster");
  await pause(false);
  await until(async () => {
    const p = await picture();
    return p.slow.modules?.rooms.some((m) => m.id === 10);
  }, 86);
  const finished = await json("/api/project");
  assert.equal(finished.credits, 0);
  assert.deepEqual(finished.records[yard].value.ids, [1, 10]);
  const retained = await watch();
  await request("/api/shared/membership/logout", {}, 204);
  await until(() => retained.s.readyState === WebSocket.CLOSED);
  await request(path + "/runtime", undefined, 401);
  console.log("PASS completed order, single charge and revocation of an open socket");
}

try {
  await run();
} finally {
  await stop();
  await rm(root, { recursive: true, force: true });
}
