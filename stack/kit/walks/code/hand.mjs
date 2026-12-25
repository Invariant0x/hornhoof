// On the ship: a first officer on the ship's own subscription and a new task with code for the agent of the joined computer.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const call = async (method, path, body) => { const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) }); const t = await r.text(); if (!r.ok) console.log(method, path, r.status, t.slice(0, 200)); return JSON.parse(t); };
const profile = (await call("GET", "/api/shared/providers/profiles")).profiles[0].id;
const write = async (name, edit) => { for (let i = 0; i < 5; i++) { const now = (await call("GET", "/api/project")).records[name]; const said = await call("POST", "/api/project", { [name]: { revision: now.revision, value: edit(now.value) } }); if (said.revisions) return; } };
await write("shared/crew", (v) => ({ ...v,
  subscriptions: [...v.subscriptions, { id: "sub-ship", name: "Stub", provider: "Local model", ownerId: "captain", machineId: "local", profileId: profile, enabled: true }],
  members: [...v.members, { id: "mira", name: "Mira", kind: "agent", role: "First officer", machineId: "local", subscriptionId: "sub-ship" }] }));
await write("shared/assignments", (v) => ({ ...v, items: [...v.items, { id: "t-hand", title: "A fifth file", detail: "MAKE-FIVE", status: "pending", code: true, ownerIds: ["dev"], acceptanceCriteria: "The file is in the task branch" }] }));
