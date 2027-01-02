// Inside the ship: `node - PHASE`.
import { person, captain, point, see, records, save, aboard, call, until, given, named } from "/stand/talk.mjs";
const phase = process.argv[2];
const owner = phase === "seed" ? person() : await captain();
const items = async () => (await records(owner))["shared/assignments"]?.value.items ?? [];
const task = async () => (await items()).find((i) => i.title === "Stand task A");

if (phase === "seed") {
  await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.test", password: "stand-password" });
  await aboard(owner, ["Mira", "Anna"]);
  const set = await save(owner, "shared/assignments", (v) => ({ ...v, scope: "site", subgoals: [{ id: "g1", title: "First file", reason: "A start is needed" }], items: [] }));
  point("an agreed sub-goal is on the board", set.status === 200, see(set));
}
if (phase === "task") {
  const made = await call(owner, "mira", "board_change", { add: [{ goalId: "g1", title: "Stand task A", detail: "Change nothing", acceptanceCriteria: "A reply", ownerIds: ["anna"] }] });
  point("the first officer writes a task under the sub-goal", (await task())?.goalId === "g1", made);
  const told = await until(90, () => named("anna", "Stand task A"));
  point("the performer's letter names the task", told, JSON.stringify(given("anna")));
}
if (phase === "accept") {
  const id = (await task())?.id;
  point("the task is on the board after a restart", !!id, JSON.stringify(await items()));
  const done = await call(owner, "anna", "board_change", { change: [{ id, status: "done", result: "Done." }] });
  point("the performer finishes it and the result waits", (await task())?.output?.text === "Done.", done);
  const accepted = await call(owner, "mira", "board_change", { change: [{ id, status: "done" }] });
  point("the first officer accepts the result", (await task())?.status === "done", accepted);
}
