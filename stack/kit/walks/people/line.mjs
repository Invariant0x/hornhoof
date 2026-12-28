// The member's line for their computer, made with the member's session.
import { person, kept } from "./lib.mjs";
const made = await person(kept("olga").cookie)("POST", "/api/shared/machines/fleet/code", {});
const { origin, server, code, fingerprint } = made.value;
console.log(JSON.stringify({ origin, server, code, fingerprint }));
