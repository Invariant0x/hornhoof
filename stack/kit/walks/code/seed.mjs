// On the ship: the key in the vault, the repository, an agent on the joined computer with its own subscription (NP)
// and a task with code for it.
import fs from "node:fs";
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const call = async (method, path, body) => { const r = await fetch(base + path, { method, headers: h, body: body && JSON.stringify(body) }); const t = await r.text(); console.error(method, path, r.status, t.slice(0, 200)); return JSON.parse(t || "{}"); };
await call("POST", "/api/shared/vault", { name: "Stand key", site: "stand.test", login: "stand", secret: process.env.KEY });
const book = await call("GET", "/api/shared/vault");
const entry = (book.entries ?? book).find((e) => e.name === "Stand key").id;
fs.mkdirSync("/data/repository", { recursive: true });
fs.writeFileSync("/data/repository/record.json", JSON.stringify({ url: "https://gitstand:8443/shop.git", branch: "main", entry }));
const node = (await call("GET", "/api/shared/machines")).machines[0].id;
const crew = (await call("GET", "/api/project")).records?.["shared/crew"];
const members = crew?.value.members ?? [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }];
await call("POST", "/api/project", { "shared/crew": { revision: crew?.revision ?? 0, value: { ...crew?.value,
  machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }, { id: node, name: "Node", platform: "Linux", online: true, ownerId: "captain" }],
  subscriptions: [{ id: "sub-node", name: "Stub Node", provider: "Local model", ownerId: "captain", machineId: node, profileId: process.env.NP, enabled: true }],
  members: [...members.filter((m) => m.kind !== "agent"), { id: "dev", name: "Anna", kind: "agent", role: "Developer", subscriptionId: "sub-node" }] } } });
const board = (await call("GET", "/api/project")).records["shared/assignments"];
await call("POST", "/api/project", { "shared/assignments": { revision: board?.revision ?? 0, value: { scope: "stand", ...board?.value, items: [...(board?.value.items ?? []),
  { id: "t-code", title: "Add a file", detail: "Add a file to the repository", status: "pending", code: true, ownerIds: ["dev"], acceptanceCriteria: "The file is in the task branch" }] } } });
console.log(node);
