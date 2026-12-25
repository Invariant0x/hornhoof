// After the restart: the notes, then a member with a subscription on the ship and a line for their computer.
import { readFileSync } from "node:fs";
import { person, point, see, captainIn, turn, said, keep } from "./lib.mjs";
const owner = await captainIn();
const { profile } = JSON.parse(readFileSync("/data/walk-ids.json", "utf8"));
// The ship sends the letter the restart tore again at once, and a direct call does not queue behind it: ask again on busy.
const asked = Date.now();
let read;
do {
  read = await turn(owner, profile, "lara", "t-two", "READ-NOTES");
  if (read.value?.code !== "busy") break;
  await new Promise((r) => setTimeout(r, 2000));
} while (Date.now() - asked < 120000);
console.error(`note: the direct call after the restart took ${Math.round((Date.now() - asked) / 1000)} s`);
point("a new conversation after a restart reads them whole", said(read, "SHA") === readFileSync("/data/walk-sha", "utf8"), see(read));
const invited = await owner("POST", "/api/shared/membership/invitations", { email: "olga@example.test" });
const member = person();
const joined = await member("POST", "/api/shared/membership/accept", { email: "olga@example.test", name: "Olga", token: invited.value?.token });
const session = await member("GET", "/api/shared/membership");
const olga = session.value?.user?.id;
point("a member signed in", joined.status === 200 && olga, see(joined) + see(session));
const code = await member("POST", "/api/shared/machines/fleet/code", {});
point("the member gets a line for their computer", code.status === 200, see(code));
keep("olga", { cookie: member.cookie(), id: olga, token: invited.value?.token });
