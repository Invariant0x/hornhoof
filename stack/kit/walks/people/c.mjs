// F101: `node c.mjs NODE_PROFILE`. The page takes a person out in these steps (crew/ui/web/leaving.ts).
import { readFileSync } from "node:fs";
import { person, point, see, captainIn, records, save, turn, kept } from "./lib.mjs";
const nodeProfile = process.argv[2];
const owner = await captainIn();
const { olgas } = JSON.parse(readFileSync("/data/walk-ids.json", "utf8"));
const olga = kept("olga");
const member = person(olga.cookie);
const fleet = async () => (await owner("GET", "/api/shared/machines")).value?.machines ?? [];
const node = (await fleet()).find((m) => m.ownerId === olga.id) ?? (await fleet())[0];
const before = await records(owner);
const human = before["shared/crew"].value.members.find((m) => m.id === olga.id) ?? { id: olga.id, name: "Olga", role: "Member", kind: "human" };
const moved = { nils: "s-olga-ship", niko: "s-olga-node" };
const set = await save(owner, "shared/crew", (v) => ({ ...v,
  machines: [...v.machines.filter((m) => m.id !== node?.id), { id: node?.id, name: "Olga's laptop", platform: "Linux", online: true, ownerId: olga.id }],
  subscriptions: [...v.subscriptions, { id: "s-olga-ship", name: "Olga on the ship", provider: "Local model", ownerId: olga.id, machineId: "local", profileId: olgas, enabled: true },
    { id: "s-olga-node", name: "Olga at home", provider: "Local model", ownerId: olga.id, machineId: node?.id, profileId: nodeProfile, enabled: true }],
  members: [...v.members.filter((m) => m.id !== olga.id), human].map((m) => moved[m.id] ? { ...m, subscriptionId: moved[m.id], machineId: m.id === "niko" ? node?.id : "local" } : m) }));
const tasked = await save(owner, "shared/assignments", (v) => ({ scope: "stand", subgoals: [], ...v, items: [...(v.items ?? []), { id: "t-olga", title: "Niko's task", detail: "Make a report", status: "done", code: false, ownerIds: ["niko"] }] }));
const there = await turn(owner, nodeProfile, "niko", "t-olga", "WRITE-ON-COMPUTER", node?.id);
point("an agent on the joined computer writes notes, kept by the ship", set.status === 200 && tasked.status === 200 && /PUT exit 0/.test(JSON.stringify(there.value)), see(set) + see(tasked) + see(there));
const inside = await member("GET", "/api/project");
point("before: the member is inside and the computer is in the fleet", inside.status === 200 && node?.ownerId === olga.id, inside.status + " " + JSON.stringify(node));
const self = await owner("POST", "/api/shared/membership/remove", { id: before["shared/crew"].value.members.find((m) => m.kind === "human")?.id ?? "captain" });
point("the captain cannot take themself out", self.status >= 400, see(self));

const out = async () => {
  const gone = await owner("POST", "/api/shared/membership/remove", { id: olga.id });
  const at = await member("GET", "/api/project");
  const signed = await owner("POST", "/api/shared/providers/profiles", { action: "delete", id: olgas });
  const revoked = await owner("POST", "/api/shared/machines/fleet/revoke", { machine: node.id });
  const subs = ["s-olga-ship", "s-olga-node"];
  const saved = await save(owner, "shared/crew", (v) => ({ ...v, subscriptions: v.subscriptions.filter((s) => !subs.includes(s.id)), machines: v.machines.filter((m) => m.id !== node.id),
    members: v.members.map((m) => subs.includes(m.subscriptionId) ? { ...m, subscriptionId: undefined, machineId: undefined } : m) }));
  return { gone, at, signed, revoked, saved };
};
const first = await out();
point("the account goes and the session is refused at once", first.gone.status === 204 && [401, 403].includes(first.at.status), see(first.gone) + " then " + first.at.status);
point("their sign-in, computer and record are taken off", first.signed.status === 200 && first.revoked.status === 204 && first.saved.status === 200, see(first.signed) + see(first.revoked) + see(first.saved));
const again = await member("POST", "/api/shared/membership/accept", { email: "olga@example.test", name: "Olga", token: olga.token });
point("the old invitation lets nobody back", again.status >= 400, see(again));
const left = await turn(owner, nodeProfile, "niko", "t-olga", "READ-NOTES", node.id);
point("their computer takes no more turns", left.status >= 400, see(left));
const computer = (await fleet()).find((m) => m.id === node.id);
point("the fleet no longer counts it", !computer || computer.revoked || computer.status === "revoked", JSON.stringify(computer));
const profiles = (await owner("GET", "/api/shared/providers/profiles")).value?.profiles ?? [];
point("the sign-in on the ship is deleted", !profiles.some((p) => p.id === olgas), JSON.stringify(profiles.map((p) => p.id)));
const after = await records(owner);
const crew = after["shared/crew"].value;
const theirs = ["nils", "niko"].map((id) => crew.members.find((m) => m.id === id));
point("their agents stay in the crew with no subscription", theirs.every((m) => m && !m.excluded && !m.subscriptionId) && !crew.subscriptions.some((s) => s.ownerId === olga.id), JSON.stringify([theirs, crew.subscriptions]));
const task = after["shared/assignments"].value.items.find((i) => i.id === "t-olga");
point("the task and its owner stay", task?.title === "Niko's task" && task.ownerIds.includes("niko"), JSON.stringify(task));
const second = await out();
point("pressed again, the same steps change nothing and do not fail", [204, 404].includes(second.gone.status) && second.saved.status === 200, see(second.gone) + see(second.signed) + see(second.revoked) + see(second.saved));
