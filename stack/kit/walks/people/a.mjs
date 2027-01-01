// Before the restart.
import { writeFileSync } from "node:fs";
import { person, point, aboard, call } from "../talk.mjs";
const owner = person();
await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.test", password: "stand-password" });
await aboard(owner, ["Lara", "Uma", "Nils", "Niko"]);
const olgas = (await owner("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stub Olga", protocol: "openai", baseUrl: `http://${process.env.HORNHOOF_INSTANCE}:8765/v1`, model: "stub-1", key: "" })).value?.active;
writeFileSync("/data/walk-ids.json", JSON.stringify({ olgas }));
// Every thirty days: none comes due while the walk goes.
const wrote = await call(owner, "lara", "set_reminder", { order: "diary-lara", minutes: 43200 });
point("lara sets a reminder by the ship's functions", wrote !== "" && !/refused|failed/.test(wrote), wrote);
const own = await call(owner, "lara", "list_reminders");
point("lara sees it", /diary-lara/.test(own), own);
const other = await call(owner, "uma", "list_reminders");
point("another agent does not see it", other !== "" && !/diary-lara/.test(other), other);
