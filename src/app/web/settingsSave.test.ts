import { describe, expect, it } from "vitest";
import { autosave } from "../../slices/shared/settings/ui/web/autosave";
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
        serverName: () => "Old",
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
        serverName: () => {
          throw Error("no server");
        },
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

  it("only a changed name is written to the server; the star motion alone writes nothing", async () => {
    for (const name of ["Old", ""]) {
      const written: string[] = [];
      const ok = await saveSettings<S>(
        { name, motion: false },
        {
          serverOwned: true,
          serverName: () => name,
          saveName: async (next) => (written.push(next), true),
          stored: () => ({ name: "Old", motion: true }),
          store: () => true,
          apply: () => undefined,
        },
      );
      expect(ok).toBe(true);
      expect(written).toEqual([]);
    }
  });

  it("a name changed back while the first write is on its way reaches the server, before the sheet is drawn again", async () => {
    const server = { name: "Aaa" };
    let answer!: () => void;
    const slow = new Promise<void>((resolve) => (answer = resolve));
    // What one drawing of the host gives the sheet: `settings` stays as drawn until the next one.
    const settings = { name: "Aaa", motion: true };
    const onSave = (next: S) =>
      saveSettings(next, {
        serverOwned: true,
        serverName: () => server.name ?? settings.name,
        saveName: async (name) => {
          await slow;
          server.name = name;
          return true;
        },
        stored: () => settings,
        store: () => true,
        apply: () => undefined,
      });
    const saver = autosave(settings, () => ({ participant: false, onSave }), () => undefined);
    saver.change({ name: "Bbb", motion: true });
    void saver.flush();
    saver.change({ name: "Aaa", motion: true });
    void saver.flush();
    answer();
    await new Promise((resolve) => setTimeout(resolve));
    expect(server.name).toBe("Aaa");
  });

  it("the settings sheet of the host saves through saveSettings, not by showing first", () => {
    expect(previewSrc).toMatch(/onSave=\{\(next\) =>\s*saveSettings\(next,/);
    expect(previewSrc).toMatch(/serverName: \(\) => server\?\.goal\(\)\?\.name \?\? settings\.name,\s*saveName: \(name\) => saveGoal\(purpose, name\),/);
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
