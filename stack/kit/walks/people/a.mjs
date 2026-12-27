// F99 before the restart: `node a.mjs STUB_URL`.
import { readFileSync, writeFileSync } from "node:fs";
import { person, point, see, records, save, turn, said } from "./lib.mjs";
const stub = process.argv[2];
const owner = person();
const setup = await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.test" });
const add = async (name) => (await owner("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name, protocol: "openai", baseUrl: stub, model: "stub-1", key: "" })).value?.active;
const profile = await add("Stub"), olgas = await add("Stub Olga");
const captain = (await records(owner))["shared/crew"]?.value.members?.find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
const agent = (id, name) => ({ id, name, kind: "agent", role: "Developer", machineId: "local", subscriptionId: "s-stub" });
const set = await save(owner, "shared/crew", (v) => ({ ...v, locale: "en", machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
  subscriptions: [{ id: "s-stub", name: "Stub", provider: "Local model", ownerId: captain.id, machineId: "local", profileId: profile, enabled: true }],
  members: [captain, agent("lara", "Lara"), agent("uma", "Uma"), agent("nils", "Nils"), agent("niko", "Niko")] }));
point("the stand is set up", setup.status === 200 && profile && olgas && set.status === 200, see(setup) + see(set));
const item = (id) => ({ id, title: "Talk " + id, detail: "Notes check", status: "done", code: false, ownerIds: ["lara", "uma"] });
const tasks = await save(owner, "shared/assignments", (v) => ({ scope: "stand", subgoals: [], ...v, items: [...(v.items ?? []), item("t-one"), item("t-two")] }));
point("two tasks without code are on the board", tasks.status === 200, see(tasks));
writeFileSync("/data/walk-ids.json", JSON.stringify({ profile, olgas }));
const wrote = await turn(owner, profile, "lara", "t-one", "WRITE-NOTES");
const sha = said(wrote, "SHA");
point("lara writes 29 KB of notes by the line", /PUT exit 0/.test(JSON.stringify(wrote.value)) && sha, see(wrote));
writeFileSync("/data/walk-sha", sha ?? "");
const more = await turn(owner, profile, "lara", "t-one", "TOO-MUCH");
point("more than 32 KB is refused", /PUT exit [1-9]/.test(JSON.stringify(more.value)), see(more));
const other = await turn(owner, profile, "uma", "t-one", "READ-NOTES");
point("another agent does not see them", /SIZE 0/.test(JSON.stringify(other.value)), see(other));
const letter = await owner("POST", "/api/shared/inbox/lara/send", { id: "w-told", text: "SAY-NOTES", binding: { subscriptionId: "s-stub", profileId: profile } });
let told = "";
for (let n = 0; n < 180 && !told; n++) {
  await new Promise((r) => setTimeout(r, 500));
  try { told = readFileSync("/tmp/told", "utf8"); } catch {}
}
point("a turn on a letter is told of the notes at its start", told === "true", see(letter) + " told=" + told);
