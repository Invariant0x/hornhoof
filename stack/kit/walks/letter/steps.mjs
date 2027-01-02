// The captain's side, inside the ship, through the ship's own HTTP alone.
import { captain, letters, person, point, save, see, send, signedIn, sleep, until } from "file:///stand/talk.mjs";

const ANSWER = "Answer of the walk, kettle-7481.";
const fail = (name, seen) => { point(name, false, seen); process.exit(0); };

const first = person();
await first("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.com", password: "stand-password" });
const owner = await captain();

const profile = await signedIn(owner);
if (!profile) process.exit(0);

const crewed = await save(owner, "shared/crew", (v) => {
  const captains = v.members?.filter((m) => m.kind === "human") ?? [];
  const humans = captains.length ? captains : [{ id: "captain", name: "Stand", role: "Owner", kind: "human" }];
  return { ...v, locale: "en", machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
    subscriptions: [{ id: "s-walk", name: "Claude", provider: "Claude", ownerId: humans[0].id, machineId: "local", profileId: profile, enabled: true }],
    members: [...humans, { id: "mira", name: "Mira", kind: "agent", role: "First officer", machineId: "local", subscriptionId: "s-walk" }] };
});
if (crewed.status !== 200) fail("the first agent is made", see(crewed));
point("the first agent is made", true);

const sent = await send(owner, "mira", "What is ready, teapot-3052?");
if (sent.status !== 201) fail("the letter is in the chat", see(sent));
point("the letter is in the chat", true);

// The terminal page, read as the browser reads it, while the answer is waited for.
const page = "/api/shared/terminals/mira";
let view, after = 0, screen = "", refused = "";
async function look() {
  if (!view) {
    const opened = await owner("POST", page + "/view", { cols: 120, rows: 36 });
    view = opened.value?.view;
    if (!view) refused = see(opened);
    return;
  }
  const seen = await owner("GET", `${page}/view/${view}?after=${after}&wait=1000`);
  if (seen.status !== 200) { refused = see(seen); view = undefined; after = 0; return; }
  after = seen.value.n;
  screen += seen.value.data ?? "";
}
// What a person reads: a move to the right is a space, other control sequences are nothing.
const text = () => screen.replace(/\x1b\[\d*C/g, " ").replace(/\x1b\[[0-9;?<>]*[a-zA-Z]|\x1b\][^\x07]*\x07|\x1b[=>78]/g, "");
const answer = await until(120, async () => {
  await look();
  return (await letters(owner, "mira")).find((l) => l.from.id === "mira" && l.text === ANSWER);
});
point("the agent's answer stands in the chat", !!answer, JSON.stringify(await letters(owner, "mira")));
// Claude folds the file it read, so the letter shows as the line that names it and the end of the turn.
const shown = () => text().includes("index.jsonl") && text().includes("Done.");
for (let i = 0; i < 5 && !shown(); i++) { await look(); await sleep(1); }
point("its terminal page shows the agent at the letter", shown(), refused || text().slice(-600));
