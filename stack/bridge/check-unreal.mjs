// Private transport test. The inert byte markers below never run in a browser or stand for a rendered scene.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";

const app = process.argv[2];
if (!app) throw Error("Provide the path to the compiled app-server");

test("isolated shipping page, session guard, types, raw ranges and revocation", async t => {
  const root = await mkdtemp(join(tmpdir(), "hh-transport-"));
  const stage = join(root, "render"), site = join(stage, "Shipping/Wasm");
  const server = spawn(resolve(app), [], {
    cwd: root, stdio: ["ignore", "pipe", "inherit"],
    env: { PATH: process.env.PATH, APP_BIND: "127.0.0.1", APP_PORT: "0",
      HOME: root, APP_DATA_DIR: join(root, "data"), APP_SYSTEM_DIR: join(root, "system"),
      HORNHOOF_PRIVATE_DIR: join(root, "private"), HORNHOOF_UNREAL_PREVIEW: stage },
  });
  const exited = once(server, "exit");
  t.after(async () => {
    if (server.exitCode === null) server.kill("SIGTERM");
    await exited;
    await rm(root, { recursive: true, force: true });
  });
  const lines = createInterface({ input: server.stdout });
  const first = (await lines[Symbol.asyncIterator]().next()).value;
  const host = first?.match(/http:\/\/127\.0\.0\.1:\d+/)?.[0];
  assert.ok(host);
  const rootUrl = host + "/api/rendercore/", url = rootUrl + "site/";
  const headers = { origin: host, "x-hornhoof": "bridge", "content-type": "application/json" };
  const post = (action, body) => fetch(host + "/api/shared/membership/" + action, {
    method: "POST", headers, body: JSON.stringify(body), signal: AbortSignal.timeout(8000),
  });
  const get = (path, fields, method = "GET") => fetch(url + path, {
    method, headers: { cookie: headers.cookie, ...fields }, signal: AbortSignal.timeout(8000),
  });
  assert.equal((await fetch(url + "index.html")).status, 401);
  const entered = await post("setup", { name: "Bridge", email: "bridge@example.test" });
  assert.equal(entered.status, 200);
  headers.cookie = entered.headers.getSetCookie()[0].split(";")[0];
  const engine = await fetch(rootUrl + "engine", { headers: { cookie: headers.cookie } });
  assert.equal(await engine.json(), "unreal");
  assert.equal((await get("index.html")).status, 404);
  await mkdir(site, { recursive: true });
  const index = "<!doctype html><html><head></head></html>";
  const raw = new TextEncoder().encode("transport-check");
  await writeFile(join(site, "index.html"), index);
  const entry = await get("index.html");
  assert.equal(entry.status, 200);
  assert.equal(entry.headers.get("cross-origin-opener-policy"), "same-origin");
  assert.equal(entry.headers.get("cross-origin-embedder-policy"), "require-corp");
  assert.equal(entry.headers.get("x-frame-options"), "SAMEORIGIN");
  assert.match(await entry.text(), /<head><script src="..\/unreal\/page.mjs" data-ready="hh-ivan-ready"/);
  assert.equal(await readFile(join(site, "index.html"), "utf8"), index);
  for (const [ext, mime] of [["wasm", "application/wasm"], ["js", "text/javascript"], ["json", "application/json"],
    ["pak", "application/octet-stream"], ["ucas", "application/octet-stream"], ["utoc", "application/octet-stream"],
    ["ushaderbytecode", "application/octet-stream"], ["stinfo", "application/octet-stream"]]) {
    const name = "sw." + ext;
    await writeFile(join(site, name), raw);
    await writeFile(join(site, name + ".br"), "unused");
    const probe = await get(name, {}, "HEAD");
    assert.equal(probe.status, 200);
    assert.equal(probe.body, null);
    assert.equal(probe.headers.get("content-type"), mime);
    assert.equal(probe.headers.get("cross-origin-resource-policy"), "same-origin");
    assert.match(probe.headers.get("cache-control"), /no-cache/);
    const slice = await get(name, { range: "bytes=2-6", "accept-encoding": "br, gzip" });
    assert.equal(slice.status, 206);
    assert.equal(slice.headers.get("content-range"), "bytes 2-6/15");
    assert.equal(slice.headers.get("content-encoding"), null);
    assert.equal(await slice.text(), "anspo");
    assert.equal((await get(name, { range: "bytes=60-" })).status, 416);
  }
  const cfg = "Engine/Config/StagedBuild_HHWeb59.ini";
  await mkdir(join(site, "Engine/Config"), { recursive: true });
  await writeFile(join(site, cfg), raw);
  await writeFile(join(site, "other.ini"), raw);
  assert.equal((await get(cfg)).status, 200);
  assert.equal((await get("other.ini")).status, 404);
  await writeFile(join(stage, "outside.bin"), raw);
  await symlink(join(stage, "outside.bin"), join(site, "link.bin"));
  await writeFile(join(site, "file.js.symbols"), raw);
  for (const path of ["link.bin", "file.js.symbols", "sw.js.br", "Wasm-Debug/file.js", "..%2F..%2Foutside.bin"]) {
    assert.equal((await get(path)).status, 404);
  }
  assert.equal((await post("logout", {})).status, 204);
  assert.equal((await get("index.html")).status, 401);
});
