import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import { gesture, point, problem, validInput } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Draft } from "../ui/web/Draft";
import Phones from "../ui/web/view";

test("no screenshot, command or task text renders before explicit selection", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Phones draft="Unsent draft" />
      </LocaleProvider>,
    );
    expect(html).toContain(copy[language].title);
    expect(html).not.toMatch(/<img|Unsent draft|LinkedIn|textarea/);
  }
});
test("map touch positions into the real frame and clamp swipe duration", () => {
  const r = { left: 50, top: 100, width: 270, height: 600 };
  expect(point(r, 1080, 2400, 185, 400)).toEqual({ x: 540, y: 1200 });
  expect(point(r, 1080, 2400, 320, 400)).toBeUndefined();
  const a = { x: 10, y: 30 },
    b = { x: 10, y: 60 };
  expect(gesture(a, b, 2, 500)).toEqual({ kind: "tap", ...a });
  expect(gesture(a, b, 40, 3000)).toEqual({ kind: "swipe", ...a, toX: b.x, toY: b.y, ms: 1000 });
  expect(validInput("Hello 100%")).toBe(true);
  expect(validInput("Hello\n")).toBe(false);
  expect(validInput("Привет")).toBe(false);
});

test("maps timeout and transport errors and keeps localized USB/Wi-Fi hints actionable", () => {
  expect(problem(new ApiError(504, "timeout"))).toBe("timeout");
  expect(problem(new ApiError(504, "gateway"))).toBe("timeout");
  expect(problem(new DOMException("timed out", "TimeoutError"))).toBe("timeout");
  expect(problem(new ApiError(503, "unavailable"))).toBe("unavailable");
  expect(problem(new ApiError(403, "denied"))).toBe("denied");

  const keys = Object.keys(copy.en).sort();
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(Object.keys(copy[language]).sort()).toEqual(keys);
    const dict = copy[language];
    expect(dict.timeout.length).toBeGreaterThan(20);
    expect(dict.unavailable.length).toBeGreaterThan(20);
    expect(dict.onlyWireless.length).toBeGreaterThan(20);
    expect(dict.usbHint).not.toBe(dict.wirelessHint);
    expect(dict.connectUsb).not.toBe(dict.connectWireless);
    expect(Object.values(dict).join(" ")).not.toMatch(/LinkedIn|host\.docker\.internal|127\.0\.0\.1/);
    const pausedHtml = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Phones paused onBack={() => undefined} draft="Unsent draft" />
      </LocaleProvider>,
    );
    expect(pausedHtml).toContain(dict.paused);
    expect(pausedHtml).not.toMatch(/<img|Unsent draft|LinkedIn/);
  }
});

test("Draft disables review when text contains disallowed C0 or C1 control characters", () => {
  for (const sample of ["Hello\u0007World", "Hello\u0085World"]) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Draft initial={sample} send={async () => false} disabled={false} />
      </LocaleProvider>,
    );
    expect(html).toMatch(new RegExp(`<button[^>]*disabled[^>]*>${copy.en.review}</button>`));
  }
});
