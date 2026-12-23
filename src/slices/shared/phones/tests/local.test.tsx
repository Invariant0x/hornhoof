import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import { AddPhone, type AddPhoneProps } from "../ui/web/AddPhone";
import { addAgain, againOf, candidatesOf, toAdd, useRegistry, type Candidate, type Shared } from "../ui/web/book";
import { problem, type Device, type Offered, type Registered } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Shelf } from "../ui/web/Phones";
import viewSrc from "../ui/web/view.tsx?raw";

// The phones of this computer and connected machines in the panel: which are offered to add, and what a click sends.
// There is no browser here: the buttons are recorded as they are rendered and pressed by hand. Made-up phones only.
const pressed = vi.hoisted(() => [] as { label: string; disabled?: boolean; press: () => void }[]);
vi.mock("#controls", async (importOriginal) => {
  const actual = await importOriginal<typeof import("#controls")>();
  const textOf = (node: unknown): string => {
    if (typeof node === "string" || typeof node === "number") return String(node);
    if (Array.isArray(node)) return node.map(textOf).join("");
    if (node && typeof node === "object" && "props" in node) {
      return textOf((node as { props?: { children?: unknown } }).props?.children);
    }
    return "";
  };
  return {
    ...actual,
    Button: (props: { children: unknown; disabled?: boolean; onClick?: () => void }) => {
      const label = textOf(props.children).trim();
      pressed.push({ label, disabled: props.disabled, press: () => props.onClick?.() });
      return <button disabled={props.disabled}>{label}</button>;
    },
  };
});
// `typed.name` overrides the customName state in AddPhone when set. While `hooks.on`, the hooks run deterministically
// so `useRegistry` can be rendered time after time with its effects run, as a browser would.
const typed = vi.hoisted(() => ({ name: undefined as string | undefined }));
const hooks = vi.hoisted(() => ({
  on: false,
  at: 0,
  state: [] as unknown[],
  deps: [] as unknown[][],
  effects: [] as (() => void)[],
}));
vi.mock("react", async (importOriginal) => {
  const actual = await importOriginal<typeof import("react")>();
  const useState = ((initial: unknown) => {
    if (!hooks.on) return actual.useState(initial === undefined && typed.name !== undefined ? typed.name : initial);
    const i = hooks.at++;
    if (!(i in hooks.state)) hooks.state[i] = initial;
    const set = (next: unknown) => {
      hooks.state[i] = typeof next === "function" ? next(hooks.state[i]) : next;
    };
    return [hooks.state[i], set];
  }) as typeof actual.useState;
  const useEffect: typeof actual.useEffect = (effect, deps = []) => {
    if (!hooks.on) return actual.useEffect(effect, deps);
    const i = hooks.at++;
    const before = hooks.deps[i];
    if (before && deps.every((dep, n) => Object.is(dep, before[n]))) return;
    hooks.deps[i] = [...deps];
    hooks.effects.push(() => void effect());
  };
  const useCallback = ((work: () => unknown, deps: unknown[]) =>
    hooks.on ? work : actual.useCallback(work, deps)) as typeof actual.useCallback;
  return { ...actual, useState, useEffect, useCallback };
});
const sent = vi.hoisted(() => ({
  calls: [] as unknown[][],
  answer: {} as unknown,
  phones: [] as unknown[],
  reported: [] as Offered[],
  fails: false,
  refusal: undefined as [number, string] | undefined,
}));
vi.mock("#api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("#api")>();
  return {
    ...actual,
    api: async (path: string, init?: RequestInit) => {
      sent.calls.push([init?.method ?? "GET", path, init?.body ?? null]);
      if (sent.fails) throw new Error("no answer");
      if (init?.method === "POST" && sent.refusal) throw new actual.ApiError(...sent.refusal);
      if (init?.method === "POST") return sent.answer;
      return path.endsWith("/reported") ? sent.reported : { phones: sent.phones };
    },
  };
});
afterEach(() => {
  pressed.length = 0;
  sent.calls.length = 0;
  sent.answer = {};
  sent.phones = [];
  sent.reported = [];
  sent.fails = false;
  sent.refusal = undefined;
  typed.name = undefined;
});

const device = (id: string, over: Partial<Device> = {}): Device => ({
  id,
  model: "Model One",
  status: "device",
  wireless: false,
  ...over,
});
const record = (id: string, over: Partial<Registered> = {}): Registered => ({
  id,
  name: `Phone ${id}`,
  owner: { id: "captain", name: "Person captain" },
  lending: true,
  state: "available",
  online: true,
  machine: null,
  model: "Model One",
  transport: "usb",
  mine: true,
  apps: [],
  ...over,
});
const lost = (id: string) =>
  record(id, { online: false, state: "offline", model: null, transport: null, problem: "unrecognized" });
const ids = (devices: Device[]) => devices.map((d) => d.id);
const posted = (body: object) => ["POST", "/api/shared/phones/phones", JSON.stringify(body)];

test("a phone of this computer is offered until the registry has as many of its kind online", () => {
  expect(ids(toAdd([device("d1")], []))).toEqual(["d1"]);
  expect(ids(toAdd([device("d1")], [record("p1")]))).toEqual([]);
  // Not the same kind, not online, or a phone of another machine: the record is not this phone.
  for (const other of [
    record("p1", { transport: "wifi" }),
    record("p1", { model: "Model Two" }),
    record("p1", { machine: "m1" }),
    lost("p1"),
  ])
    expect(ids(toAdd([device("d1")], [other]))).toEqual(["d1"]);
  // Two alike and one record: which of them it is cannot be told, and adding one again is harmless.
  expect(ids(toAdd([device("d1"), device("d2")], [record("p1")]))).toEqual(["d1", "d2"]);
  expect(ids(toAdd([device("d1"), device("d2")], [record("p1"), record("p2")]))).toEqual([]);
  // Only a phone that is ready is offered, and only such a one counts.
  expect(ids(toAdd([device("d1"), device("d2", { status: "offline" })], [record("p1")]))).toEqual([]);
  expect(ids(toAdd([device("d1", { status: "unauthorized" })], []))).toEqual([]);
});

test("nothing is offered without the list of this computer's phones or before the registry is known", () => {
  expect(toAdd(undefined, [])).toEqual([]);
  expect(toAdd([device("d1")], undefined)).toEqual([]);
  expect(againOf(undefined, [lost("p1")])).toBeUndefined();
  expect(againOf([device("d1")], undefined)).toBeUndefined();
});

test("a lost record is added again only when it is the one and the phone to add is the one", () => {
  expect(againOf([device("d1")], [lost("p1")])).toEqual({ phone: lost("p1"), device: "d1" });
  expect(againOf([device("d1")], [lost("p1"), lost("p2")])).toBeUndefined();
  expect(againOf([device("d1"), device("d2")], [lost("p1")])).toBeUndefined();
  expect(againOf([], [lost("p1")])).toBeUndefined();
  expect(againOf([device("d1")], [{ ...lost("p1"), mine: undefined }])?.device).toBe("d1");
});

test("candidates combine local and connected-machine phones without duplicates or lost-record collisions", () => {
  const remote: Offered = { ref: "r-1", model: "Remote Model", transport: "wifi" };
  expect(candidatesOf([device("d1"), device("d2")], [remote])).toEqual([
    { ref: "d1", model: "Model One", wireless: false, remote: false, order: 1 },
    { ref: "d2", model: "Model One", wireless: false, remote: false, order: 2 },
    { ref: "r-1", model: "Remote Model", wireless: true, remote: true },
  ]);
  // The device matched to a lost record is handled by Add again on that record, not duplicated here.
  expect(candidatesOf([device("d1")], [remote], { phone: lost("p1"), device: "d1" })).toEqual([
    { ref: "r-1", model: "Remote Model", wireless: true, remote: true },
  ]);
});

const renderAdd = (over: Partial<AddPhoneProps> = {}, language: "en" | "ru" | "pt-BR" = "en") => {
  const props: AddPhoneProps = {
    devices: [],
    candidates: [],
    registeredCount: 0,
    busy: "",
    off: false,
    onAdd: async () => undefined,
    onRefresh: () => undefined,
    onDone: () => undefined,
    ...over,
  };
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <AddPhone {...props} />
    </LocaleProvider>,
  );
};

test("inline AddPhone shows USB and Wi-Fi steps and adds a chosen local or connected-machine phone", async () => {
  const added: string[][] = [];
  let closed = 0;
  const candidates: Candidate[] = [
    { ref: "d1", model: "Model One", wireless: false, remote: false },
    { ref: "r-1", model: "Remote Model", wireless: true, remote: true },
  ];
  typed.name = "  Kitchen phone ";
  const html = renderAdd({
    devices: [device("d1")],
    candidates,
    onAdd: async (ref, name) => {
      added.push([ref, name]);
      return record("p1", { name });
    },
    onDone: () => {
      closed += 1;
    },
  });
  expect(html).toContain(copy.en.addUsbStep);
  expect(html).toContain(copy.en.addWifiStep);
  expect(html).toContain(copy.en.addHere);
  expect(html).toContain(copy.en.addMachine);
  expect(html).toContain("Model One");
  expect(html).toContain("Remote Model");
  expect(html).not.toMatch(/serial|adb -s/i);
  pressed.find((b) => b.label === copy.en.addPhone)!.press();
  await new Promise((r) => setTimeout(r));
  expect(added).toEqual([["d1", "Kitchen phone"]]);
  expect(closed).toBe(1);
});

test("inline AddPhone stays open on failed add (no fake success) and shows actionable empty state with Refresh", async () => {
  let closed = 0;
  let refreshed = 0;
  const candidate: Candidate = { ref: "d1", model: "Model One", wireless: false, remote: false };
  renderAdd({
    devices: [device("d1")],
    candidates: [candidate],
    onAdd: async () => undefined,
    onDone: () => {
      closed += 1;
    },
  });
  pressed.find((b) => b.label === copy.en.addPhone)!.press();
  await new Promise((r) => setTimeout(r));
  expect(closed).toBe(0);

  for (const language of ["en", "ru", "pt-BR"] as const) {
    pressed.length = 0;
    const words = copy[language];
    const emptyHtml = renderAdd({ devices: [], candidates: [], onRefresh: () => void (refreshed += 1) }, language);
    expect(emptyHtml, language).toContain(words.addUsbStep);
    expect(emptyHtml, language).toContain(words.addWifiStep);
    expect(emptyHtml, language).toContain(words.addNone);
    pressed.find((b) => b.label === words.reload)!.press();
    const authHtml = renderAdd({ devices: [device("d1", { status: "unauthorized" })], candidates: [] }, language);
    expect(authHtml, language).toContain(words.addWaitingAuth);
    const doneHtml = renderAdd({ devices: [device("d1")], candidates: [], registeredCount: 1 }, language);
    expect(doneHtml, language).toContain(words.addAllAdded);
  }
  expect(refreshed).toBe(3);
});

/** `useRegistry` as it lives on the screen: each call is one render, then the effects whose dependencies changed. */
function screen(words = copy.en) {
  hooks.state = [];
  hooks.deps = [];
  return (devices: Device[] | undefined, paused = false): Shared => {
    hooks.on = true;
    hooks.at = 0;
    const shared = useRegistry(paused, devices, words);
    hooks.on = false;
    hooks.effects.splice(0).forEach((run) => run());
    return shared;
  };
}
const answered = () => new Promise((done) => setTimeout(done));
/** How many times the registry has been asked for its records since the last look. */
const reads = () =>
  sent.calls.splice(0).filter(([method, path]) => method === "GET" && String(path).endsWith("/phones/phones")).length;

test("the registry is read again when what is in the list changes or refresh is called, not on every poll", async () => {
  const render = screen();
  render([device("d1"), device("d2")]);
  expect(reads()).toBe(1);
  await answered();
  render([device("d1"), device("d2")]);
  render([device("d2"), device("d1")]);
  expect(reads()).toBe(0);
  render([device("d1"), device("d2")]).refresh();
  render([device("d1"), device("d2")]);
  expect(reads()).toBe(1);
  for (const change of [{ status: "offline" as const }, { model: "Model Two" }, { wireless: true }, {}]) {
    render([device("d1"), device("d2", change)]);
    expect(reads(), JSON.stringify(change)).toBe(1);
  }
  render([device("d1")]);
  expect(reads()).toBe(1);
});

test("a phone stays offered while the registry is read again, and failed reads keep screen state", async () => {
  const records = [record("p1", { transport: "wifi" })];
  sent.phones = records;
  const render = screen();
  render([device("d1")]);
  await answered();
  expect(ids(render([device("d1")]).toAdd)).toEqual(["d1"]);
  const both = [device("d1"), device("d2", { model: "Model Two" })];
  expect(ids(render(both).toAdd)).toEqual(["d1"]);
  await answered();
  expect(ids(render(both).toAdd)).toEqual(["d1", "d2"]);
  expect(ids(render([device("d1")]).toAdd)).toEqual(["d1"]);
  await answered();
  sent.fails = true;
  render(both);
  await answered();
  const after = render(both);
  expect(after.phones).toEqual(records);
  expect(ids(after.toAdd)).toEqual(["d1"]);
});

test("Add sends the phone id and name, merges the server phone without duplicates, and re-reads", async () => {
  const render = screen();
  const list = [device("d1")];
  sent.reported = [{ ref: "r-1", model: "Remote Model", transport: "wifi" }];
  render(list);
  await answered();
  sent.calls.length = 0;
  const created = record("p1", { name: "Kitchen phone" });
  sent.answer = created;
  sent.phones = [created];
  const result = await render(list).onAdd("d1", "Kitchen phone");
  expect(result).toEqual(created);
  expect(sent.calls).toEqual([posted({ device: "d1", name: "Kitchen phone" })]);
  const updated = render(list);
  expect(updated.phones).toEqual([created]);
  expect(updated.notice).toEqual({ id: "p1", text: copy.en.added });
  expect(updated.toAdd).toEqual([]);
  expect(reads()).toBe(1);
  // Adding a connected-machine phone removes it from offered/candidates and appends it without duplicating existing ones.
  const remoteCreated = record("p2", { name: "Lab phone", machine: "m1", model: "Remote Model", transport: "wifi" });
  sent.answer = remoteCreated;
  sent.phones = [created, remoteCreated];
  sent.reported = [];
  await render(list).onAdd("r-1", "Lab phone");
  const afterRemote = render(list);
  expect(afterRemote.phones).toEqual([created, remoteCreated]);
  expect(afterRemote.offered).toEqual([]);
  expect(afterRemote.candidates).toEqual([]);
  expect(afterRemote.notice).toEqual({ id: "p2", text: copy.en.added });
});

test("Add again sends the name the record has, and says when it was another phone", async () => {
  sent.answer = record("p1");
  expect(await addAgain({ phone: lost("p1"), device: "d1" }, copy.en)).toBeUndefined();
  expect(sent.calls).toEqual([posted({ device: "d1", name: "Phone p1" })]);
  sent.answer = record("p9");
  expect(await addAgain({ phone: lost("p1"), device: "d1" }, copy.en)).toBe(copy.en.otherPhone);
});

const shelf = (
  phones: Registered[],
  extra: Partial<Parameters<typeof Shelf>[0]> = {},
  language: "en" | "ru" | "pt-BR" = "en",
) => {
  const nothing = () => undefined;
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Shelf phones={phones} busy="" paused={false} onLend={nothing} onSave={nothing} {...extra} />
    </LocaleProvider>,
  );
};

test("a lost record says so in every language and, when it can be, is added again with one press", () => {
  const again = { phone: lost("p1"), device: "d1" };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = copy[language];
    pressed.length = 0;
    const agains: unknown[] = [];
    const html = shelf([lost("p1")], { again, onAgain: (a) => void agains.push(a) }, language);
    expect(html, language).toContain(words.lost);
    pressed.find((b) => b.label === words.addAgain)!.press();
    expect(agains).toEqual([again]);
    expect(shelf([record("p1")], {}, language)).not.toContain(words.lost);
  }
  pressed.length = 0;
  const two = shelf([lost("p1"), lost("p2")]);
  expect(two.split(copy.en.lost)).toHaveLength(3);
  expect(pressed.filter((b) => b.label === copy.en.addAgain)).toEqual([]);
});

test("while the server is paused or a call is under way the buttons wait", () => {
  const again = { phone: lost("p1"), device: "d1" };
  for (const extra of [{ paused: true }, { busy: "p1" }]) {
    pressed.length = 0;
    shelf([lost("p1")], { again, ...extra });
    expect(pressed.find((b) => b.label === copy.en.addAgain)!.disabled).toBe(true);
  }
  pressed.length = 0;
  typed.name = "Kitchen phone";
  renderAdd({
    devices: [device("d1")],
    candidates: [{ ref: "d1", model: "Model One", wireless: false, remote: false }],
    off: true,
  });
  expect(pressed.find((b) => b.label === copy.en.addPhone)!.disabled).toBe(true);
});

test("the screen uses a single inline AddPhone panel joined to the registry without duplicate card forms", () => {
  expect(viewSrc).toContain("<AddPhone");
  expect(viewSrc).not.toContain("<Addable");
  expect(viewSrc).toContain("<Project paused={props.paused}>");
  expect(viewSrc).toContain("show(devices)");
});

const REFUSALS = [
  [503, "phone_key_unavailable"],
  [409, "phone_busy"],
  [403, "phone_not_allowed"],
] as const;

test("a refusal about the phone or the key has its own name, and the others keep theirs", () => {
  for (const [status, code] of REFUSALS) expect(problem(new ApiError(status, code))).toBe(code);
  expect(problem(new ApiError(403, "denied"))).toBe("denied");
  expect(problem(new ApiError(403, "forbidden"))).toBe("denied");
  expect(problem(new ApiError(401, "unauthorized"))).toBe("denied");
  expect(problem(new ApiError(504, "gateway"))).toBe("timeout");
  expect(problem(new ApiError(503, "something_new"))).toBe("unavailable");
});

test("a refused Add reports what happened in every language with no fake success", async () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = copy[language];
    for (const [status, code] of REFUSALS) {
      const render = screen(words);
      const list = [device("d1")];
      render(list);
      await answered();
      sent.refusal = [status, code];
      const result = await render(list).onAdd("d1", "Kitchen phone");
      expect(result).toBeUndefined();
      const said = render(list);
      expect(said.phones).toEqual([]);
      expect(said.notice, `${language} ${code}`).toEqual({ id: "d1", text: words[code], error: true });
      expect([words.unavailable, words.denied]).not.toContain(words[code]);
      expect(words[code]).not.toMatch(/ADB|phone_/);
      expect(
        renderAdd(
          {
            devices: list,
            candidates: [{ ref: "d1", model: "Model One", wireless: false, remote: false }],
            notice: said.notice,
          },
          language,
        ),
      ).toContain(words[code]);
      sent.refusal = undefined;
    }
  }
});

test("Add again refused for want of the key says the same, on the record", async () => {
  sent.phones = [lost("p1")];
  const render = screen();
  const list = [device("d1")];
  render(list);
  await answered();
  sent.refusal = [503, "phone_key_unavailable"];
  const before = render(list);
  before.onAgain!(before.again!);
  await answered();
  expect(render(list).notice).toEqual({ id: "p1", text: copy.en.phone_key_unavailable, error: true });
});
