import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { APPS_MAX, CHROME, add, allow, appsText, lend, offered, parseApps, registered, validPackage } from "../ui/web/client";
import type { Registered } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Registry, Shelf } from "../ui/web/Phones";
import viewSrc from "../ui/web/view.tsx?raw";
import Phones from "../ui/web/view";

// Made-up phones and packages: nothing here names a real phone, person or app.
const NOTES = "com.example.notes";
const mine: Registered = {
  id: "p1",
  name: "Kitchen phone",
  owner: { id: "captain", name: "Person captain" },
  lending: true,
  state: "available",
  online: true,
  mine: true,
  apps: [NOTES, CHROME],
};
const theirs: Registered = {
  id: "p2",
  name: "Hall phone",
  owner: { id: "mate", name: "Person mate" },
  lending: true,
  state: "available",
  online: true,
};
const noop = () => undefined;
const shelf = (phones: Registered[], extra: Partial<Parameters<typeof Shelf>[0]> = {}, language: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Shelf phones={phones} busy="" paused={false} onLend={noop} onSave={noop} {...extra} />
    </LocaleProvider>,
  );
const buttons = (html: string) =>
  (html.match(/<button\b[\s\S]*?<\/button>/g) ?? []).map((b) => b.replace(/<[^>]*>/g, "").trim());

const calls = vi.hoisted(() => [] as { path: string; init?: RequestInit }[]);
vi.mock("#api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("#api")>();
  return {
    ...actual,
    api: async (path: string, init?: RequestInit) => {
      calls.push({ path, init });
      return {};
    },
  };
});
afterEach(() => {
  calls.length = 0;
});

test("a package name is one by the rules the server holds to", () => {
  for (const good of [NOTES, "a.b", "A.B", "a_b.c1", CHROME]) expect(validPackage(good), good).toBe(true);
  for (const bad of ["", "a", "a.", ".a", "a..b", "1a.b", "a.1b", "a.b-c", "a.b c", "a.b\n", "a.b/c", `com.${"a".repeat(200)}`])
    expect(validPackage(bad), JSON.stringify(bad)).toBe(false);
});

test("the list is one package per line, trimmed, without blanks and repeats, and says what is wrong with it", () => {
  expect(parseApps(` ${NOTES} \n\n${CHROME}\r\n${NOTES}\n`)).toEqual({ apps: [NOTES, CHROME], bad: [], tooMany: false });
  expect(parseApps("")).toEqual({ apps: [], bad: [], tooMany: false });
  const wrong = parseApps(`${NOTES}\nnot a package\nsingle`);
  expect(wrong.bad).toEqual(["not a package", "single"]);
  expect(wrong.apps).toEqual([NOTES]);
  const many = Array.from({ length: APPS_MAX + 1 }, (_, n) => `com.example.app${n}`);
  expect(parseApps(many.join("\n")).tooMany).toBe(true);
  expect(parseApps(many.slice(0, APPS_MAX).join("\n")).tooMany).toBe(false);
  expect(appsText([NOTES, CHROME])).toBe(`${NOTES}\n${CHROME}`);
  expect(parseApps(appsText([NOTES, CHROME])).apps).toEqual([NOTES, CHROME]);
});

test("the calls of the registry go where the server has them, with nothing but what the person chose", async () => {
  await registered(new AbortController().signal);
  await offered(new AbortController().signal);
  await add("r-1", "Kitchen phone");
  await lend("p1", false);
  await lend("p/1", true);
  await allow("p1", [NOTES]);
  const seen = calls.map(({ path, init }) => [init?.method ?? "GET", path, init?.body ?? null]);
  expect(seen).toEqual([
    ["GET", "/api/shared/phones/phones", null],
    ["GET", "/api/shared/phones/phones/reported", null],
    ["POST", "/api/shared/phones/phones", JSON.stringify({ device: "r-1", name: "Kitchen phone" })],
    ["POST", "/api/shared/phones/phones/p1/stop", null],
    ["POST", "/api/shared/phones/phones/p%2F1/resume", null],
    ["PUT", "/api/shared/phones/phones/p1/apps", JSON.stringify({ apps: [NOTES] })],
  ]);
});

test("every team member sees the same phone controls", () => {
  const html = shelf([mine, theirs]);
  expect(html).toContain(mine.name);
  expect(html).toContain(theirs.name);
  expect(html).toMatch(/<textarea[^>]*>com\.example\.notes\ncom\.android\.chrome<\/textarea>/);
  expect(html.match(/<textarea/g)).toHaveLength(2);
  expect(buttons(html).filter((b) => b === copy.en.lendStop)).toHaveLength(2);
  expect(buttons(html).filter((b) => b === copy.en.appsSave)).toHaveLength(2);
});

test("a stopped phone offers Resume and not Stop, and every button waits while a call is under way or the server is paused", () => {
  const stopped = { ...mine, lending: false, state: "owner" as const };
  expect(buttons(shelf([stopped]))).toContain(copy.en.lendResume);
  expect(buttons(shelf([stopped]))).not.toContain(copy.en.lendStop);
  expect(shelf([stopped])).toContain(copy.en.stopped);
  for (const html of [shelf([mine], { busy: "p1" }), shelf([mine], { paused: true })])
    expect(html.match(/<button\b[^>]*>/g)!.every((b) => /disabled/.test(b))).toBe(true);
});

test("the project shelf has no duplicate add input and shows per-phone status notices", () => {
  const html = shelf([mine]);
  expect(html).not.toMatch(/<input[^>]*>/);
  const told = shelf([mine], { notice: { id: "p1", text: copy.en.added } });
  expect(told).toContain(copy.en.added);
});

test("the registry is on the screen of the phones, below the phones of this computer", () => {
  expect(viewSrc).toContain("<Registry paused={props.paused} />");
});

test("the notice of what an agent may see of the screen is always there, in every language, whatever the lists are", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = copy[language].frameNotice;
    expect(words.length).toBeGreaterThan(60);
    for (const html of [
      shelf([], {}, language),
      shelf([mine, theirs], {}, language),
      shelf([], { paused: true }, language),
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <Registry />
        </LocaleProvider>,
      ),
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <Phones />
        </LocaleProvider>,
      ),
    ])
      expect(html, language).toContain(words);
  }
  expect(copy.ru.frameNotice).toBe(
    "Агенты, работающие с этим телефоном, могут получать снимки его экрана. При облачной модели снимок получает поставщик модели. Чтобы освободить телефон, нажмите «Остановить».",
  );
  expect(viewSrc).toContain("<Registry");
});

test("a phone its machine does not see says so, in every language, and one that is seen does not", () => {
  const away = { ...theirs, state: "offline" as const, online: false, problem: "not_listed" };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = copy[language].notListed;
    expect(shelf([away], {}, language), language).toContain(words);
    expect(shelf([theirs], {}, language), language).not.toContain(words);
    expect(shelf([{ ...away, problem: "offline" }], {}, language), language).not.toContain(words);
  }
});
