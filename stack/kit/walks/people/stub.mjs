// Each mark is one bash line with the agent's own vault line.
import { readFileSync, writeFileSync } from "node:fs";
const curl = 'curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_VAULT_LINE"';
const write = (who, size) => `{ echo "diary-${who}"; head -c ${size} /dev/zero | tr '\\0' x; echo; } > n.txt && ${curl} --data-binary @n.txt "$HORNHOOF_VAULT/notes"; echo "PUT exit $?"; echo "SHA $(sha256sum n.txt | cut -c1-64)"`;
const read = `${curl} -o r.txt "$HORNHOOF_VAULT/notes"; echo "GET exit $?"; echo "SIZE $(wc -c < r.txt)"; echo "SHA $(sha256sum r.txt | cut -c1-64)"; head -c 40 r.txt`;
const commands = {
  "WRITE-NOTES": write("lara", 30000),
  "TOO-MUCH": write("lara", 33000),
  "WRITE-ON-COMPUTER": write("niko", 2000),
  "READ-NOTES": read,
};
export default (said, body) => {
  if (said.includes("SAY-NOTES")) {
    const how = "/tmp/hornhoof-docs/vault.md";
    writeFileSync("/tmp/told", String(body.includes("/tmp/hornhoof-docs") && body.includes("vault.md:") && readFileSync(how, "utf8").includes("$HORNHOOF_VAULT/notes")));
  }
  return commands[Object.keys(commands).find((mark) => said.includes(mark))];
};
