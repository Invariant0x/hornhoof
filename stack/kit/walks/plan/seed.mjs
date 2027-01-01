// On the ship: the captain, a local-model subscription, a first officer and a developer.
import { person, aboard } from "/stand/talk.mjs";
const owner = person();
await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.com", password: "stand-password" });
await aboard(owner, ["Mira", "Lev"]);
