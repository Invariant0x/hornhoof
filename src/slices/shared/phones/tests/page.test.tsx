import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError } from "#api";
import { LocaleProvider, type Language } from "#locale";
import { AddPhone } from "../ui/web/AddPhone";
import { add, lend, offered, pair, problem, registered, type Offered, type Registered } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Shelf, type ShelfProps } from "../ui/web/Phones";

// Made-up phones: nothing here names a real phone or person.
const connected: Registered = {
  id: "p1",
  name: "Kitchen phone",
  owner: { id: "captain", name: "Person captain" },
  lending: true,
  state: "busy",
  online: true,
  holder: "Lara",
  screen: "s1",
};
const disconnected: Registered = { ...connected, id: "p2", name: "Hall phone", lending: false, holder: null };
const unpaired: Offered = { ref: "r1", model: null, transport: "wifi", state: "unpaired", address: "192.0.2.7:37215" };
const cable: Offered = { ref: "r2", model: null, transport: "usb", state: "unauthorized" };
const ready: Offered = { ref: "r3", model: "Model One", transport: "usb" };

const nothing = () => undefined;
const shelf = (extra: Partial<ShelfProps>, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Shelf
        phones={[]}
        nearby={[]}
        busy=""
        read
        off={false}
        opening=""
        onLend={nothing}
        onAdd={nothing}
        onOpen={nothing}
        onPair={nothing}
        reread={nothing}
        {...extra}
      />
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

test("the calls go where the server has them, with nothing but what the person chose", async () => {
  await registered(new AbortController().signal);
  await offered(new AbortController().signal);
  await add("r-1", "Kitchen phone");
  await lend("p/1", true);
  await pair({ code: "123456" });
  const seen = calls.map(({ path, init }) => [init?.method ?? "GET", path, init?.body ?? null]);
  expect(seen).toEqual([
    ["GET", "/api/shared/phones/phones", null],
    ["GET", "/api/shared/phones/phones/reported", null],
    ["POST", "/api/shared/phones/phones", JSON.stringify({ device: "r-1", name: "Kitchen phone" })],
    ["POST", "/api/shared/phones/phones/p%2F1/resume", null],
    ["POST", "/api/shared/phones/phones/pair", JSON.stringify({ code: "123456" })],
  ]);
});

test("a connected phone says who holds it and has its two buttons; a disconnected one waits nearby", () => {
  const html = shelf({ phones: [connected, disconnected] });
  expect(html).toContain("Held by Lara");
  expect(buttons(html)).toEqual([copy.en.show, copy.en.disconnect, copy.en.connect]);
  expect(html.indexOf(copy.en.nearGroup)).toBeLessThan(html.indexOf(disconnected.name));
});

test("a connected phone that is off line leads to the window of connecting", () => {
  const html = shelf({ phones: [{ ...connected, online: false, screen: undefined }] });
  expect(html).toContain(copy.en.notOnline);
  expect(buttons(html)).toEqual([copy.en.connect, copy.en.disconnect]);
});

test("the pool is always there, and each phone in it has what can be done from here", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(shelf({}, language)).toContain(copy[language].poolEmpty);
  }
  const html = shelf({ nearby: [unpaired, cable, ready] });
  expect(html).not.toContain(copy.en.poolEmpty);
  expect(html).toContain(copy.en.allow);
  // The one not yet allowed has no button; the address is shown only to tell several unpaired apart.
  expect(buttons(html)).toEqual([copy.en.connect, copy.en.connect]);
  expect(html).not.toContain(unpaired.address);
});

test("the window has a QR for Android's pairing and one field for the code", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <AddPhone onDone={nothing} />
    </LocaleProvider>,
  );
  expect(html).toContain('src="data:image/svg+xml,');
  expect(html.match(/<input\b/g)).toHaveLength(1);
});

test("what pairing answers has its own words in every language", () => {
  for (const code of ["code", "not_seen", "paired_unseen"] as const) {
    expect(problem(new ApiError(409, code))).toBe(code);
    for (const language of ["en", "ru", "pt-BR"] as const) expect(copy[language][code].length).toBeGreaterThan(10);
  }
});
