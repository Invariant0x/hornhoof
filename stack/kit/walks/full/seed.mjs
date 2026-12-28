// On the ship: an agent for each CLI, all on the joined computer, and a letter to each.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const call = async (method, path, body) => { const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) }); const t = await r.text(); console.log(method, path, r.status, t.slice(0, 200)); return JSON.parse(t || "{}"); };
const node = (await call("GET", "/api/shared/machines")).machines[0].id;
const crew = (await call("GET", "/api/project")).records?.["shared/crew"];
const members = crew?.value.members ?? [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }];
const kinds = [["claude", "Claude", "p18f3e24000000001"], ["antigravity", "Antigravity", "p18f3e24000000002"], ["kimi", "Kimi", "p18f3e24000000003"], ["plan", "ChatGPT", "p18f3e24000000004"]];
await call("POST", "/api/project", { "shared/crew": { revision: crew?.revision ?? 0, value: { ...crew?.value,
  machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }, { id: node, name: "Node", platform: "Linux", online: true, ownerId: "captain" }],
  subscriptions: kinds.map(([k, provider, profileId]) => ({ id: "sub-" + k, name: "Full " + k, provider, ownerId: "captain", machineId: node, profileId, enabled: true })),
  members: [...members.filter((m) => m.kind !== "agent"), ...kinds.map(([k]) => ({ id: "dev-" + k, name: "Agent " + k, kind: "agent", role: "Developer", subscriptionId: "sub-" + k }))] } } });
for (const [k, , profileId] of kinds)
  await call("POST", `/api/shared/inbox/dev-${k}/send`, { id: "s-" + k, text: "Hello", binding: { subscriptionId: "sub-" + k, profileId, machineId: node } });
