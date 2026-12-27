import { afterEach, describe, expect, it, vi } from "vitest";
import { save } from "#storage";
import { config } from "../ui/web/config";
import { defaults, submission } from "../ui/web/model";

// F65: what this browser remembers as the settings. Older saves must not lose the person's star motion or their ship's name,
// and the limits an older form kept are not carried on.
function browser(initial?: unknown) {
  const map = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => void map.set(key, value),
    removeItem: (key: string) => void map.delete(key),
  });
  // The key is the one the client's own storage writes, not a copy of it.
  save("settings", null);
  const key = [...map.keys()][0] ?? "";
  if (initial !== undefined) map.set(key, JSON.stringify(initial));
  return { key, map };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("config(): the settings this browser remembers", () => {
  it("reads what the current client writes: the name and the star motion", () => {
    browser({ name: "Маяк", motion: false });
    expect(config()).toEqual({ name: "Маяк", motion: false });
  });

  it("drops the limits an older form kept, and only those", () => {
    browser({ name: "Маяк", motion: false, cpu: 17, memory: 17, disk: 4 });
    const stored = config();
    expect(stored).toEqual({ name: "Маяк", motion: false });
    expect(Object.keys(stored).sort()).toEqual(["motion", "name"]);
  });

  it("keeps the star motion and the name of an older save whose name is not valid by today's rule", () => {
    for (const old of ["K", "Keel №1", "Ship_1"]) {
      browser({ name: old, motion: false });
      expect(config(), old).toEqual({ name: old.trim(), motion: false });
    }
  });

  it("takes the name and the motion apart: an unusable name leaves the motion, an unusable motion leaves the name", () => {
    for (const name of ["", "   ", "a".repeat(33), 5]) {
      browser({ name, motion: false });
      expect(config(), String(name)).toEqual({ name: defaults.name, motion: false });
    }
    browser({ name: "Маяк", motion: "yes" });
    expect(config()).toEqual({ name: "Маяк", motion: defaults.motion });
  });

  it("is the defaults when there is no usable document", () => {
    browser();
    expect(config()).toEqual(defaults);
    for (const junk of [null, "text", 5, [], { name: 5 }, { motion: "yes" }]) {
      browser(junk);
      expect(config(), JSON.stringify(junk)).toEqual(defaults);
    }
  });
});

describe("config() and the language", () => {
  // The key the client keeps the language under: src/platform/web/ui/locale.tsx:6 (a constant that is not exported).
  const LOCALE = "hornhoof.locale.v1";

  it("the language the client keeps under its own key survives the round of reading and saving the settings", () => {
    const { map } = browser({ name: "Маяк", motion: false, cpu: 17 });
    map.set(LOCALE, "ru");
    const cfg = config();
    save("settings", submission({ ...cfg, motion: true }, cfg, false));
    expect(config()).toEqual({ name: "Маяк", motion: true });
    expect(map.get(LOCALE)).toBe("ru");
  });
});

describe("the round: read, save only the star motion, read again", () => {
  it("keeps the name of an older save and the motion that was chosen; neither «Keel» nor the default motion comes back", () => {
    for (const old of ["K", "Keel №1", "Ship_1"]) {
      browser({ name: old, motion: false });
      for (const motion of [true, false, true]) {
        const cfg = config();
        const next = submission({ ...cfg, motion }, cfg, false);
        expect(next, `${old} ${motion}`).toEqual({ name: old, motion });
        save("settings", next);
        expect(config(), `${old} ${motion}`).toEqual({ name: old, motion });
      }
    }
  });
});

describe("a name that cannot be shown safely is not taken from the browser", () => {
  it("control and direction-changing characters give the default name and leave the motion", () => {
    for (const bad of ["Ma\u202Eya", "Ma\u2066ya", "Ma\u202Aya", "Ma\u2069ya", "Ma\nya", "Ma\u0007ya", "\u202Eship"]) {
      browser({ name: bad, motion: false });
      expect(config(), JSON.stringify(bad)).toEqual({ name: defaults.name, motion: false });
    }
  });
});
