// F46: every write of the crew from the host goes through `keepHidden`, so what `reachable` hid only for display
// (a subscription of a computer that is not listed) is not lost. A new place that writes the crew fails here.
import { expect, it } from "vitest";

const sources = import.meta.glob(["./**/*.{ts,tsx}", "!./**/*.test.{ts,tsx}"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

/** The object literal that opens at `at`, braces matched. */
function objectAt(source: string, at: number) {
  let depth = 0;
  for (let i = at; i < source.length; i++) {
    if (source[i] === "{") depth++;
    else if (source[i] === "}" && --depth === 0) return source.slice(at, i + 1);
  }
  return source.slice(at);
}

/** Every place that writes the crew, and whether what it writes was declared through `keepHidden` of the stored crew. */
function crewWrites(files: Record<string, string>) {
  const writes: { file: string; kept: boolean }[] = [];
  for (const [file, source] of Object.entries(files)) {
    if (file === "./project.ts") continue; // the store itself
    const kept = (name: string | undefined, before: number) => {
      const declared = [...source.slice(0, before).matchAll(new RegExp(`const ${name} = `, "g"))].at(-1);
      if (!name || !declared) return false;
      return /^keepHidden\(\s*server\??\.crew\(\)\s*,/.test(source.slice(declared.index + declared[0].length));
    };
    for (const call of source.matchAll(/\.start\(\{/g)) {
      const records = objectAt(source, call.index + call[0].length - 1);
      const crew = /[{,]\s*crew(?:\s*:\s*(\w+))?\s*(?=[,}])/.exec(records);
      if (crew) writes.push({ file, kept: kept(crew[1] ?? "crew", call.index) });
    }
    for (const call of source.matchAll(/\bsaveTeam\(/g)) {
      const name = /^saveTeam\(\s*server\s*,\s*(\w+)\s*[,)]/.exec(source.slice(call.index))?.[1];
      writes.push({ file, kept: kept(name, call.index) });
    }
  }
  return writes;
}

it("F46: no write of the crew bypasses keepHidden; except the first crew and what is made of the stored crew itself", () => {
  const writes = crewWrites(sources);
  expect(writes.filter((w) => w.kept).map((w) => w.file)).toEqual(Array(6).fill("./preview.tsx"));
  // `ensureProject`: the project has no crew yet, so nothing can be hidden. `rewriteCrew` (F101) and the join of one
  // account (F100) change the stored crew.
  expect(writes.filter((w) => !w.kept).map((w) => w.file).sort()).toEqual(["./Access.tsx", "./preview.tsx", "./preview.tsx"]);
  for (const [file, source] of Object.entries(sources)) {
    if (file === "./project.ts") continue;
    expect(source, file).not.toMatch(/putCrew\(|put\(\s*"shared\/crew"|server\.start\((?!\{)/);
  }
});

it("F100: the join nobody asked for waits out a write, is made of the stored crew and is shown before it is sent", () => {
  const join = /useSignIns\([\s\S]*?\n  \}\);\n/.exec(sources["./preview.tsx"]!)![0];
  expect(join).toMatch(/server\?\.crew\(\)[\s\S]*server!?\.busy[\s\S]*team\(namedCrew\([\s\S]*saveTeam\(server, data, true\)/);
  expect(join).not.toMatch(/hiringTeam|commitDirectory/);
});
