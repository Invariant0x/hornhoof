import { describe, expect, it } from "vitest";
import { saveSettings, shownName } from "./settingsSave";
import previewSrc from "./preview.tsx?raw";
import wordsSrc from "./words.ts?raw";

type S = { name: string; motion: boolean };

function harness(server: boolean, local: S = { name: "Old", motion: true }) {
  const stored: S[] = [];
  const shown: S[] = [];
  const names: string[] = [];
  return {
    stored,
    shown,
    names,
    run: (next: S) =>
      saveSettings(next, {
        serverOwned: true,
        saveName: async (name) => (names.push(name), server),
        stored: () => local,
        store: (value) => (stored.push(value), true),
        apply: (value) => shown.push(value),
      }),
  };
}

describe("saving the settings of a hosted project (F65)", () => {
  it("a name the server refuses is not shown and nothing is written to this browser", async () => {
    const h = harness(false);
    expect(await h.run({ name: "Nova", motion: false })).toBe(false);
    expect(h.names).toEqual(["Nova"]);
    expect(h.shown).toEqual([]);
    expect(h.stored).toEqual([]);
  });

  it("a name the server accepts is shown; this browser keeps only its motion, not the server's name", async () => {
    const h = harness(true);
    expect(await h.run({ name: "Nova", motion: false })).toBe(true);
    expect(h.shown).toEqual([{ name: "Nova", motion: false }]);
    expect(h.stored).toEqual([{ name: "Old", motion: false }]);
  });

  it("a project of this browser alone stores and shows what was saved", async () => {
    const stored: S[] = [];
    const shown: S[] = [];
    const ok = await saveSettings<S>(
      { name: "Nova", motion: true },
      {
        serverOwned: false,
        saveName: async () => {
          throw Error("no server");
        },
        stored: () => ({ name: "Old", motion: false }),
        store: (value) => (stored.push(value), true),
        apply: (value) => shown.push(value),
      },
    );
    expect(ok).toBe(true);
    expect(stored).toEqual([{ name: "Nova", motion: true }]);
    expect(shown).toEqual([{ name: "Nova", motion: true }]);
  });

  it("the settings sheet of the host saves through saveSettings, not by showing first", () => {
    expect(previewSrc).toMatch(/onSave=\{\(next\) =>\s*saveSettings\(next,/);
    expect(previewSrc).not.toMatch(/const stored = save\("settings", next\);\s*configure\(next\);/);
  });
});


describe("a hosted project without a ship name yet (F02/F65)", () => {
  it("is shown as unnamed in the interface language, never as a stock name", () => {
    expect(shownName("", "Корабль без имени")).toBe("Корабль без имени");
    expect(shownName("   ", "Unnamed ship")).toBe("Unnamed ship");
    expect(shownName("Nova", "Unnamed ship")).toBe("Nova");
  });
  it("the host passes the shown name to the bridge, and the unnamed label exists in en, ru and pt-BR", () => {
    expect(previewSrc).toMatch(/name=\{shownName\(settings\.name, t\.unnamed\)\}/);
    expect(previewSrc).not.toMatch(/^\s*name=\{settings\.name\}$/m);
    for (const word of ["Unnamed ship", "Корабль без имени", "Nave sem nome"]) expect(wordsSrc).toContain(word);
    expect(wordsSrc).not.toMatch(/unnamed: "(Keel|Киль)"/);
  });
});
