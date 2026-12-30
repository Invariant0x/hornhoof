// On the joined computer, as its own captain: `node - sign|gone`.
import fs from "node:fs";
import { captain, point, signedIn, until } from "/stand/talk.mjs";

if (process.argv[2] === "sign") {
  const profile = await signedIn(await captain());
  if (profile) console.log("profile " + profile);
}
if (process.argv[2] === "gone") {
  // The core keeps a folder of its own for each agent it knows.
  const lent = () => fs.readdirSync("/data/aicore", { recursive: true }).filter((path) => /(^|\/)peer_[^/]*$/.test(path));
  point("the computer put out keeps nothing of her", await until(60, () => lent().length === 0), lent().join(" "));
}
