// The two Blender runs emit non-overlapping subsets of one furniture plan.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [root, models] = process.argv.slice(2);
const entries = ["core", "wing"]
  .flatMap((name) => JSON.parse(readFileSync(join(root, name, "furniture.json"), "utf8")).entries)
  .sort((a, b) => a.code - b.code);
for (const values of [entries.map((v) => v.code), entries.map((v) => v.key), entries.flatMap((v) => v.seats)]) {
  if (new Set(values).size !== values.length) throw Error("Duplicated furnishing or seat ID");
}
const serial = JSON.stringify({ entries }, (_, v) => (typeof v === "number" ? +v.toFixed(5) : v), 2);
writeFileSync(join(models, "furniture.json"), serial + "\n");
