// Shared by the steps: they run inside the ship.
import { readFileSync, writeFileSync } from "node:fs";
export const base = "http://127.0.0.1:8080";
export const point = (name, ok, seen = "") => console.error((ok ? "PASS " : "FAIL ") + name + (ok ? "" : " :: " + String(seen).slice(0, 500)));
export function person(cookie) {
  const h = { origin: base, "x-hornhoof": "bridge", ...(cookie ? { cookie } : {}) };
  const call = async (method, path, body) => {
    let r;
    // A turn that never answers is one red point, not the end of the steps after it.
    try { r = await fetch(base + path, { method, signal: AbortSignal.timeout(280000), headers: { ...h, ...(body ? { "content-type": "application/json" } : {}) }, body: body && JSON.stringify(body) }); } catch (e) { return { status: 0, value: e.name + " " + method + " " + path }; }
    const set = (r.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
    if (set) h.cookie = set;
    const t = await r.text();
    let value; try { value = JSON.parse(t); } catch { value = t.slice(0, 300); }
    return { status: r.status, value };
  };
  call.cookie = () => h.cookie;
  return call;
}
export const see = (r) => r.status + " " + JSON.stringify(r.value);
export async function captainIn() {
  const owner = person();
  await owner("POST", "/api/shared/membership/local", {});
  return owner;
}
export const records = async (owner) => (await owner("GET", "/api/project")).value.records ?? {};
export async function save(owner, name, change) {
  const now = (await records(owner))[name];
  return owner("POST", "/api/project", { [name]: { revision: now?.revision ?? 0, value: change(now?.value ?? {}) } });
}
export const keep = (name, value) => writeFileSync("/tmp/" + name, JSON.stringify(value));
export const kept = (name) => JSON.parse(readFileSync("/tmp/" + name, "utf8"));
export const turn = (owner, profile, agentId, taskId, message, node) =>
  owner("POST", (node ? `/api/shared/machines/${node}/providers/chat` : "/api/shared/providers/chat"), { expectedProfile: profile, agentId, taskId, message });
export const said = (r, key) => new RegExp(key + " ([0-9a-f]+)").exec(JSON.stringify(r.value))?.[1];
