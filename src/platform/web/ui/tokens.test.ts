// @ts-expect-error The web build has no Node types; only this test reads files.
import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";

// The production build drops a CSS module imported for its side effect only, and every `--ui-*` with it.
test("a stylesheet imported for its side effect is not a CSS module", () => {
  const dropped = (readdirSync("src", { recursive: true }) as string[])
    .filter((name) => /\.tsx?$/.test(name))
    .filter((name) => /^import\s+["'][^"']+\.module\.css["']/m.test(readFileSync("src/" + name, "utf8") as string));
  expect(dropped).toEqual([]);
});
