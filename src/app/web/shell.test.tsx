import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LocaleProvider } from "#locale";
import { hasWorld, WorldlessNav } from "./shell";

describe("a host without a world", () => {
  it("knows a world from the slices the server lists", () => {
    expect(hasWorld([{ id: "shared/crew" }, { id: "directions/ship/flight" }])).toBe(true);
    expect(hasWorld([{ id: "shared/crew" }, { id: "shared/inbox" }])).toBe(false);
    expect(hasWorld([])).toBe(false);
  });

  it("offers the existing tabs only: Tasks is the home, no Bridge and no Shipyard", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <WorldlessNav page="tasks" go={() => undefined} labels={{ chat: "Центр связи", tasks: "Задачи", crew: "Команда", settings: "Настройки" }} />
      </LocaleProvider>,
    );
    expect(html).toContain("Задачи");
    expect(html).toContain("Команда");
    expect(html).toContain("Центр связи");
    expect(html).not.toContain("Мостик");
    expect(html).not.toContain("Верфь");
    expect(html).toContain('aria-current="page"');
  });
});

// The world is an optional module of the host: its screens are loaded only when the server lists a world.
import worldSrc from "./world.tsx?raw";
import lazySrc from "./lazyWorld.tsx?raw";

describe("the world as an optional module", () => {
  const screens = ["Bridge", "Sound", "Yard", "Decor", "Life", "Hulls", "Ark", "Awakening", "HullPinGate", "HullIntegrityBanner"];
  it("world.tsx keeps functions and types only: no screen of the world is imported eagerly there", () => {
    for (const name of screens) expect(worldSrc).not.toMatch(new RegExp(`\\b${name}\\b[^\\n]*from "\\.\\./\\.\\./slices`));
    expect(worldSrc).not.toMatch(/default as (Sound|Yard|Decor|Life|Hulls|Ark|Awakening)\b/);
  });
  it("every screen of the world is loaded through a dynamic import of one module", () => {
    expect(lazySrc).toMatch(/import\("\.\/worldViews"\)/);
    for (const name of screens) expect(lazySrc).toContain(name);
  });
});
