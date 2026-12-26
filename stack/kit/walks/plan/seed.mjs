// On the ship: the captain, a local-model subscription, a first officer and a developer.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const set = await fetch(base + "/api/shared/membership/setup", { method: "POST", headers: h, body: JSON.stringify({ name: "Stand", email: "stand@example.com" }) });
h.cookie = (set.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const call = async (method, path, body) => {
  const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) });
  const t = await r.text(); if (r.status > 299) console.log(method, path, r.status, t.slice(0, 200));
  try { return JSON.parse(t); } catch { return {}; }
};
const key = (await call("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stub", protocol: "openai", baseUrl: "http://stub:8765/v1", model: "stub-1", key: "stand-key" })).active;
const now = (await call("GET", "/api/project")).records?.["shared/crew"];
const captain = (now?.value.members ?? []).find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
const agent = (id, name, role) => ({ id, name, kind: "agent", role, machineId: "local", subscriptionId: "s-key" });
await call("POST", "/api/project", { "shared/crew": { revision: now?.revision ?? 0, value: { ...now?.value, locale: "en",
  machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
  subscriptions: [{ id: "s-key", name: "Stub", provider: "Local model", ownerId: "captain", machineId: "local", profileId: key, enabled: true }],
  members: [captain, agent("mira", "Mira", "First officer"), agent("lev", "Lev", "Developer")] } } });
