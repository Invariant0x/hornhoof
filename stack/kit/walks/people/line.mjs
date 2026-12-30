// The member's line for their computer, made with the member's session.
import { readFileSync } from "node:fs";
import { person } from "../talk.mjs";
const made = await person(JSON.parse(readFileSync("/tmp/olga", "utf8")).cookie)("POST", "/api/shared/machines/fleet/code", {});
const { origin, server, code, fingerprint } = made.value;
console.log(JSON.stringify({ origin, server, code, fingerprint }));
