import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";

// There is no browser here: the state is kept between two drawings and the effects of the first are run by hand, so the screen is drawn
// with what it has read.
const drawn = vi.hoisted(() => ({
  states: [] as unknown[],
  at: 0,
  effects: [] as (() => void | (() => void))[],
  deps: [] as unknown[][],
  refs: [] as { current: unknown }[],
  refAt: 0,
  ensureAddress: undefined as ComponentProps<typeof View>["ensureAddress"],
}));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (first: unknown) => {
    const at = drawn.at++;
    if (!(at in drawn.states)) drawn.states[at] = typeof first === "function" ? first() : first;
    const set = (next: unknown) => {
      drawn.states[at] = typeof next === "function" ? next(drawn.states[at]) : next;
    };
    return [drawn.states[at], set];
  },
  useRef: (first: unknown) => (drawn.refs[drawn.refAt++] ??= { current: first }),
  useEffect: (effect: () => void | (() => void), deps: unknown[]) => {
    drawn.effects.push(effect);
    drawn.deps.push(deps);
  },
}));

// The buttons and fields of the last drawing, to be pressed and typed into as the person does.
type Held = { children?: unknown; label?: string; onClick?: () => void; onChange?: (e: { target: { value: string } }) => void };
const held = vi.hoisted(() => ({ controls: [] as unknown[] }));
vi.mock("#controls", async (original) => {
  const real = await original<typeof import("#controls")>();
  return {
    ...real,
    Button: (props: ComponentProps<typeof real.Button>) => {
      held.controls.push(props);
      return <real.Button {...props} />;
    },
    Field: (props: ComponentProps<typeof real.Field>) => {
      held.controls.push(props);
      return <real.Field {...props} />;
    },
  };
});

// Submitting the form copies the visible command without requesting another one.
const forms = vi.hoisted(() => ({ submit: undefined as undefined | ((e: { preventDefault: () => void }) => void) }));
vi.mock("react/jsx-dev-runtime", async (original) => {
  const real = await original<{ jsxDEV: (type: unknown, props: Record<string, unknown>, ...rest: unknown[]) => unknown }>();
  return {
    ...real,
    jsxDEV: (type: unknown, props: Record<string, unknown>, ...rest: unknown[]) => {
      if (type === "form") forms.submit = props.onSubmit as typeof forms.submit;
      return real.jsxDEV(type, props, ...rest);
    },
  };
});

function draw() {
  drawn.at = 0;
  drawn.refAt = 0;
  drawn.effects = [];
  drawn.deps = [];
  held.controls = [];
  return renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View ensureAddress={drawn.ensureAddress} />
    </LocaleProvider>,
  );
}

/** A screen that has drawn nothing yet, with what the host gives it. */
function fresh() {
  drawn.states = [];
  drawn.refs = [];
  drawn.ensureAddress = undefined;
}

/** The screen after it has read the fleet (this answer). */
async function screen(fleet: () => Response) {
  fresh();
  const answer = vi.fn(async (path: string) => {
    if (path.endsWith("/machines")) return fleet();
    if (path.endsWith("/fleet/code")) return Response.json({ expiresAt: null });
    return Response.json({});
  });
  vi.stubGlobal("fetch", answer);
  vi.stubGlobal("window", { setInterval: () => 0, clearInterval: () => {} });
  try {
    draw();
    for (const effect of drawn.effects) effect();
    // The fleet only, no code inspection before issuing a command.
    await new Promise((done) => setTimeout(done, 20));
    expect(answer).toHaveBeenCalledTimes(1);
    expect(answer.mock.calls.some(([path]) => path.endsWith("/fleet/code"))).toBe(false);
    return draw();
  } finally {
    vi.unstubAllGlobals();
  }
}

const unreadable = () => Response.json({ error: "private-storage" }, { status: 503 });

test("F69: a fleet that could not be read is said to be so and is not shown as empty", async () => {
  const markup = await screen(unreadable);
  expect(markup).toContain("Не удалось обновить список");
  expect(markup).not.toContain("Машин пока нет");
});

test("F69: an empty remote fleet does not contradict the host computer list", async () => {
  const markup = await screen(() => Response.json({ machines: [], you: { id: "alice", owner: true } }));
  expect(markup).not.toContain("Машин пока нет");
  expect(markup).not.toContain("Не удалось обновить список");
  expect(markup).not.toContain('role="alert"');
});

const words = (node: unknown): string =>
  Array.isArray(node) ? node.map(words).join("") : typeof node === "string" ? node : "";
/** The control of the last drawing with this label or with these words on it. */
function control(name: string) {
  const found = (held.controls as Held[]).find((one) => one.label === name || words(one.children) === name);
  if (!found) throw new Error("no control: " + name);
  return found;
}
/** Time for what was asked of the server to come back and be set; then the screen is drawn again. */
async function settled() {
  await new Promise((done) => setTimeout(done, 20));
  return draw();
}

afterEach(() => {
  vi.unstubAllGlobals();
});

const codeFor = (origin: string) => () =>
  Response.json({ code: "A".repeat(43), origin, server: "ab".repeat(32), expiresAt: Math.floor(Date.now() / 1000) + 3600 });
/** What is read after the effects of the last drawing have run. */
async function read() {
  for (const effect of drawn.effects) effect();
  return settled();
}
type Answers = {
  owner?: boolean;
  issue?: () => Response;
  ensureAddress?: ComponentProps<typeof View>["ensureAddress"];
  expiresAt?: number | null;
};
/** The screen with no panel open, after it has learnt who the person is, with these answers of the server. */
async function loaded({
  owner = true,
  issue = codeFor("https://studio.example"),
  ensureAddress,
  expiresAt = null,
}: Answers = {}) {
  fresh();
  drawn.ensureAddress = ensureAddress;
  const answer = vi.fn(async (path: string, init?: RequestInit) => {
    if (path.endsWith("/machines")) return Response.json({ machines: [], you: { id: "alice", owner } });
    if (path.endsWith("/fleet/code")) return init?.method === "POST" ? issue() : Response.json({ expiresAt });
    return Response.json({});
  });
  vi.stubGlobal("fetch", answer);
  vi.stubGlobal("window", { setInterval: () => 0, clearInterval: () => {} });
  draw();
  return { markup: await read(), answer };
}
/** The person presses a button of the last drawing; what was asked of the server comes back. */
async function press(name: string) {
  control(name).onClick?.();
  draw();
  return read();
}
const addButton = "Добавить машину";
async function opened(button: string, answers?: Answers) {
  const { answer } = await loaded(answers);
  return { markup: await press(button), answer };
}
const adding = (answers?: Answers) => opened(addButton, answers);

test.each([true, false])("F69: opening the panel gives a selectable command to each participant (owner %s)", async (owner) => {
  const { markup, answer } = await adding({ owner });
  expect(markup).not.toMatch(/Локальная сеть|Внешний доступ|Машин пока нет/);
  expect(markup).toMatch(/<textarea[^>]*aria-label="Команда"[^>]*>curl -fsS .*install\.sh/);
  expect(markup).toMatch(/<\/textarea><button[^>]*aria-label="Скопировать команду"[^>]*><svg/);
  expect(markup).not.toContain(">Скопировать команду<");
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  forms.submit?.({ preventDefault: () => {} });
  const copied = await settled();
  expect(copied).toMatch(/<\/textarea><button[^>]*aria-label="Скопировано"[^>]*><svg/);
  expect(copied).not.toContain(">Скопировано<");
  expect(copied).toContain("Ждём подключения компьютера");
  expect(writeText).toHaveBeenCalledWith(expect.stringMatching(/^curl -fsS .*install\.sh.* 50 50$/));
  expect(answer.mock.calls.filter(([, init]) => init?.method === "POST")).toHaveLength(1);
});

test("F69: when copying fails the same command can still be selected by hand", async () => {
  await adding();
  vi.stubGlobal("navigator", {});
  forms.submit?.({ preventDefault: () => {} });
  const markup = await settled();
  expect(markup).toContain("Скопируйте команду вручную");
  expect(markup).toContain("install.sh");
});

test("F69: no executable command is offered without a usable installer address", async () => {
  for (const issue of [
    codeFor("http://127.0.0.1:8080"),
    () => Response.json({ code: "A".repeat(43), origin: "https://192.168.1.10:47100", server: "ab".repeat(32), fingerprint: "cd".repeat(32) }),
  ]) {
    const { markup } = await adding({ issue });
    expect(markup).not.toContain("Настройки → Общие");
    expect(markup).toContain("Не удалось получить адрес подключения");
    expect(markup).toContain("Повторить");
    expect(markup).not.toMatch(/<textarea|install\.sh/);
  }
});

test("F69: the command waits for an address and the panel shows progress immediately", async () => {
  let resolve!: () => void;
  const waiting = new Promise<void>((done) => { resolve = done; });
  const issue = vi.fn(codeFor("https://studio.example"));
  await loaded({ ensureAddress: () => waiting, issue });
  control(addButton).onClick?.();
  const progress = draw();
  expect(progress).toContain("Готовим команду");
  expect(progress).not.toContain("install.sh");
  expect(issue).not.toHaveBeenCalled();
  resolve();
  expect(await settled()).toContain("install.sh");
  expect(issue).toHaveBeenCalledTimes(1);
});

test("F69: an unavailable address can be retried without leaving the panel", async () => {
  const ensureAddress = vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce(undefined);
  const issue = vi.fn(codeFor("https://studio.example"));
  const { markup } = await adding({ ensureAddress, issue });
  expect(markup).toContain("Проверьте сеть");
  expect(issue).not.toHaveBeenCalled();
  const restored = await press("Повторить");
  expect(restored).toContain("install.sh");
  expect(restored).not.toContain("Проверьте сеть");
  expect(ensureAddress).toHaveBeenCalledTimes(2);
  expect(issue).toHaveBeenCalledTimes(1);
});

test("F69: the fleet refreshes on return and every two seconds without overlapping or polling a hidden tab", () => {
  fresh();
  const page = Object.assign(new EventTarget(), { hidden: true });
  const timers = new Map<number, () => void>();
  const answer = vi.fn((_path: string, _init: RequestInit) => new Promise<Response>(() => {}));
  vi.stubGlobal("fetch", answer);
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", { setInterval: (run: () => void, ms: number) => timers.set(ms, run), clearInterval: () => {} });
  draw();
  const cleanup = drawn.effects.map((effect) => effect());
  const visible = (show: boolean) => {
    page.hidden = !show;
    page.dispatchEvent(new Event("visibilitychange"));
  };
  const reads = () => answer.mock.calls.filter(([url]) => url.endsWith("/machines"));
  const tick = timers.get(2000)!;
  tick();
  expect(answer).not.toHaveBeenCalled();
  visible(true);
  expect(reads()).toHaveLength(1);
  tick();
  expect(reads()).toHaveLength(1);
  visible(false);
  expect(reads()[0]?.[1].signal?.aborted).toBe(true);
  tick();
  expect(reads()).toHaveLength(1);
  visible(true);
  expect(reads()).toHaveLength(2);
  for (const stop of cleanup) stop?.();
  visible(true);
  expect(reads()).toHaveLength(2);
});

test("F69: only a fresh check of the issued command can close the panel", async () => {
  const { markup, answer } = await adding();
  expect(markup).toContain("install.sh");
  const checks = () => answer.mock.calls.filter(([url, init]) => url.endsWith("/fleet/code") && init?.method !== "POST");
  expect(checks()).toHaveLength(0);
  const closed = await read();
  expect(checks()).toHaveLength(1);
  expect(closed).not.toContain("install.sh");
  expect(closed).toContain('aria-expanded="false"');
});

test("F69: the panel opened again keeps a command nobody used and makes a new one after it was used", async () => {
  const issue = vi.fn(codeFor("https://studio.example"));
  let used = false;
  await loaded({ issue });
  const answer = globalThis.fetch;
  let expiresAt: number | null = null;
  vi.stubGlobal("fetch", async (path: string, init?: RequestInit) => {
    if (path.endsWith("/fleet/code") && init?.method !== "POST") return Response.json({ expiresAt: used ? null : expiresAt });
    const response = await answer(path, init);
    if (path.endsWith("/fleet/code")) expiresAt = (await response.clone().json()).expiresAt;
    return response;
  });
  const again = async () => {
    control(addButton).onClick?.();
    draw();
    control(addButton).onClick?.();
    draw();
    return settled();
  };
  control(addButton).onClick?.();
  draw();
  expect(await settled()).toContain("install.sh");
  expect(await again()).toContain("install.sh");
  expect(issue).toHaveBeenCalledTimes(1);
  used = true;
  expect(await again()).toContain("install.sh");
  expect(issue).toHaveBeenCalledTimes(2);
});
