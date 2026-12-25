// What agents read is English: instruction files, feature.json and code comments. Screen texts, recognised
// words quoted in «» or backticks, test data and the owner's plans are not looked at.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";

const whole = /(^|\/)(AGENTS|ARCHITECTURE|SOURCE)\.md$|(^|\/)feature\.json$|^standard\/.*\.(md|json)$|^decisions\/(README\.md|canon-for-projects\.md|p4-finite-iterations\.md|worlds)/;
const code = /\.(rs|[cm]?[jt]sx?|sh|ya?ml|toml|css)$|(^|\/)Dockerfile[^/]*$/;
const comment = /^\s*(\/\/|\/\*|\* |#(?![[!]))/;

const found = [];
for (const file of execFileSync("git", ["ls-files", "-z"], { encoding: "utf8" }).split("\0")) {
  // CI removes .github before lint, git still lists it.
  if ((!whole.test(file) && !code.test(file)) || !existsSync(file)) continue;
  readFileSync(file, "utf8").split("\n").forEach((line, i) => {
    const own = comment.test(line) ? line.replace(/"[^"]*"/g, "") : whole.test(file) ? line : "";
    if (/\p{Script=Cyrillic}/u.test(own.replace(/«[^»]*»|`[^`]*`/g, ""))) found.push(`${file}:${i + 1}: ${line.trim().slice(0, 100)}`);
  });
}
if (found.length) {
  console.error(`Russian text where agents read, write it in English:\n${found.join("\n")}`);
  process.exit(1);
}
