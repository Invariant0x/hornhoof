// After the restart: the reminder, then a member with a line for their computer.
import { writeFileSync } from "node:fs";
import { person, point, see, captain, call } from "../talk.mjs";
const owner = await captain();
const read = await call(owner, "lara", "list_reminders");
point("after a restart the reminder is still there", /diary-lara/.test(read), read);
const invited = await owner("POST", "/api/shared/membership/invitations", { email: "olga@example.test" });
const member = person();
const joined = await member("POST", "/api/shared/membership/accept", { email: "olga@example.test", name: "Olga", password: "stand-password", token: invited.value?.token });
const session = await member("GET", "/api/shared/membership");
const olga = session.value?.user?.id;
point("a member signed in", joined.status === 200 && olga, see(joined) + see(session));
const code = await member("POST", "/api/shared/machines/fleet/code", {});
point("the member gets a line for their computer", code.status === 200, see(code));
writeFileSync("/tmp/olga", JSON.stringify({ cookie: member.cookie(), id: olga, token: invited.value?.token }));
