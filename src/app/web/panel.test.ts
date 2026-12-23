import { describe, expect, it } from "vitest";
import { windowOf, type Panel } from "./panel";
import previewSrc from "./preview.tsx?raw";

describe("the window of a panel", () => {
  it("«О программе» is shown in the window of «Настройки», so the settings draft is not rebuilt", () => {
    expect(windowOf("about")).toBe(windowOf("settings"));
  });

  it("every other panel keeps a window of its own", () => {
    const others: Panel[] = ["tasks", "crew", "dashboard", "vault", "hulls", "invite", "phone", "terminal"];
    expect(new Set(others.map(windowOf)).size).toBe(others.length);
    for (const panel of others) expect(windowOf(panel)).toBe(panel);
  });

  it("the host keeps the window mounted when the panel changes inside it", () => {
    const windows = previewSrc.match(/<Window\b[^>]*\bkey=\{[^}]+\}/g);
    expect(windows).toEqual([expect.stringMatching(/\bkey=\{windowOf\(shownPanel\)\}/)]);
  });
});
