// @ts-expect-error The web build has no Node types; only this test reads files.
import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";

// A line on a surface cut by `clip-path: polygon` is sliced off with the corner. A framed cut surface is
// `CutFrame` of `#controls`, which draws the line as a ground under the face.
const styles = (readdirSync("src", { recursive: true }) as string[]).filter((name) => name.endsWith(".css"));

/** `selector { declarations }` of a stylesheet, at any depth of `@media` and `@container`. */
const rules = (css: string) =>
  [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{};]+)\{([^{}]*)\}/g)].map(([, selectors, body]) => ({
    // What an element is, without the state it is in.
    selectors: selectors!.split(/,(?![^(]*\))/).map((s) => s.replace(/\[[^\]]*\]|:(?!:)[a-z-]+(\([^)]*\))?/g, "").replace(/\s+/g, " ").trim()),
    body: body!,
  }));

const cuts = /(^|;)\s*clip-path\s*:\s*(polygon|var\()/;
// Every way a line is drawn by hand: a border, an outline, an inset shadow, or a ground shown around the face.
const lines = new RegExp(
  "(^|;)\\s*(" +
    [
      "(border(-(top|right|bottom|left|inline|block)(-(start|end))?)?(-width)?|outline(-width)?)\\s*:\\s*(?!\\s*(none|0)\\b)[^;]*\\S",
      "box-shadow\\s*:[^;]*inset 0 0 0 [1-9]",
      "(padding|inset)\\s*:\\s*[12]px\\s*(;|$)",
    ].join("|") +
    ")",
);

test("no rule outside the platform draws a line on a surface it cuts", () => {
  expect(styles.length).toBeGreaterThan(20);
  const broken = styles.flatMap((name) => {
    // The ship is a game of its own look.
    if (name.startsWith("platform/") || name.startsWith("slices/directions/ship/")) return [];
    const all = rules(readFileSync("src/" + name, "utf8") as string);
    const cut = new Set(all.filter((r) => cuts.test(r.body)).flatMap((r) => r.selectors));
    const lined = new Set(all.filter((r) => lines.test(r.body)).flatMap((r) => r.selectors));
    return [...cut].filter((s) => lined.has(s)).map((s) => `${name} ${s}`);
  });
  expect(broken).toEqual([]);
});
