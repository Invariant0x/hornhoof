import { describe, expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LanguageMenu, Select } from "#controls";
import { LocaleProvider } from "#locale";
import { computePlacement, edgeEnabled, initialActive, matchTypeahead, stepEnabled, type SelectOption } from "./selectLogic";

const opts: readonly SelectOption[] = [
  { value: "a", label: "Alpha" },
  { value: "b", label: "Bravo", disabled: true },
  { value: "c", label: "Charlie" },
  { value: "d", label: "Русский" },
  { value: "ci", label: "Cinder" },
];

describe("Select & LanguageMenu", () => {
  test("accessible trigger, prop forwarding, and hidden options when closed", () => {
    const html = renderToStaticMarkup(
      <Select id="role" className="custom" disabled value="c" options={opts} onChange={() => {}} aria-label="Role" />,
    );
    expect(html).toContain('id="role"');
    expect(html).toContain('aria-haspopup="listbox"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain("Charlie");
    expect(html).not.toMatch(/<select|role="listbox"/);
  });

  test("LanguageMenu keeps wrapper and chosen label", () => {
    const html = renderToStaticMarkup(<LocaleProvider initial="en"><LanguageMenu /></LocaleProvider>);
    expect(html).toMatch(/^<div[^>]*><button[^>]*type="button"/);
    expect(html).toContain('aria-label="Language, English"');
  });

  test("navigation, typeahead, and placement clamp/flip", () => {
    expect([initialActive(opts, "b"), edgeEnabled(opts, true), stepEnabled(opts, 0, 1), stepEnabled(opts, 2, -1, 10)]).toEqual([0, 4, 2, 0]);
    expect([matchTypeahead(opts, "b", 0), matchTypeahead(opts, "c", 0), matchTypeahead(opts, "ci", 2), matchTypeahead(opts, "ру", 0)]).toEqual([-1, 2, 4, 3]);
    const below = computePlacement({ top: 200, bottom: 243, left: 100, right: 320 }, { left: 0, top: 0, width: 1200, height: 800 }, 220, 200, 220, "start");
    const above = computePlacement({ top: 540, bottom: 583, left: 560, right: 690 }, { left: 100, top: 200, width: 600, height: 400 }, 220, 420, 200, "end");
    expect([below.placement, below.top, above.placement, above.left >= 108 && above.left + 220 <= 692]).toEqual(["bottom", 248, "top", true]);
  });
});
