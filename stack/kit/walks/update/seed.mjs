// On the ship: an agent on the ship and one on the joined computer, each on its computer's own sign-in (NP: the
// computer's) at the model stub. Prints the computer's id.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const read = async (path) => (await fetch(base + path, { headers: h })).json();
const profile = (await read("/api/shared/providers/profiles")).profiles.at(-1).id;
const node = (await read("/api/shared/machines")).machines?.[0]?.id;
const crew = (await read("/api/project")).records?.["shared/crew"];
const members = crew?.value.members ?? [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }];
const agent = (id, name, role, machineId, subscriptionId) => ({ id, name, kind: "agent", role, machineId, subscriptionId });
const value = {
  ...crew?.value,
  locale: "en",
  machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }, { id: node, name: "Node", platform: "Linux", online: true, ownerId: "captain" }],
  subscriptions: [
    { id: "sub-stub", name: "Stub", provider: "Local model", ownerId: "captain", machineId: "local", profileId: profile, enabled: true },
    { id: "sub-node", name: "Stub Node", provider: "Local model", ownerId: "captain", machineId: node, profileId: process.env.NP, enabled: true },
  ],
  members: [...members.filter((m) => m.kind === "human"), agent("mira", "Mira", "First officer", "local", "sub-stub"), agent("tom", "Tom", "Developer", node, "sub-node")],
};
const made = await fetch(base + "/api/project", { method: "POST", headers: h, body: JSON.stringify({ "shared/crew": { revision: crew?.revision ?? 0, value } }) });
console.error("crew", made.status, node ? "with the joined computer" : "NO joined computer");
console.log(node);
