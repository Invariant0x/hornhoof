import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { DayLabel, MessageFoot, dayStarts, dayWords } from "./ChatTime";

const now = new Date(2026, 11, 24, 9, 0).getTime();

afterEach(() => vi.useRealTimers());

test("a day is named today, yesterday, by its date, and with the year when it is another one", () => {
  expect(dayWords(new Date(2026, 11, 24, 0, 1).getTime(), now, "ru")).toBe("Сегодня");
  expect(dayWords(new Date(2026, 11, 23, 23, 59).getTime(), now, "ru")).toBe("Вчера");
  expect(dayWords(new Date(2026, 11, 21, 12, 0).getTime(), now, "ru")).toBe("21 декабря");
  expect(dayWords(new Date(2025, 11, 21, 12, 0).getTime(), now, "ru")).toContain("2025");
  expect(dayWords(now, now, "en")).toBe("Today");
});

test("a day opens at its first line, and a line without a time opens none", () => {
  const monday = new Date(2026, 11, 21, 23, 59).getTime();
  const tuesday = new Date(2026, 11, 22, 0, 1).getTime();
  const lines = [{}, { at: monday }, { at: monday + 1 }, {}, { at: tuesday }, { at: tuesday + 1 }];
  expect(dayStarts(lines)).toEqual([undefined, monday, undefined, undefined, tuesday, undefined]);
});

test("a line shows its time and the whole date in the title; a line without a time shows none", () => {
  vi.useFakeTimers({ now });
  const html = renderToStaticMarkup(<MessageFoot at={now} />);
  expect(html).toContain(`dateTime="${new Date(now).toISOString()}"`);
  expect(html).toContain(`title="${new Date(now).toLocaleString("en")}"`);
  expect(renderToStaticMarkup(<MessageFoot />)).toBe("");
  expect(renderToStaticMarkup(<DayLabel />)).toBe("");
  expect(renderToStaticMarkup(<DayLabel at={now} />)).toContain("Today");
});
