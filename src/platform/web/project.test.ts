import { afterEach, expect, it, vi } from "vitest";
import type { Session } from "@contract";
import { allowStorageWrites, ApiError } from "./api";
import { ProjectClient, type ProjectWiring } from "./project";

type R = { a: number; b: number; c: number };
const wiring: ProjectWiring<R> = {
  project: "/api/p",
  people: "/api/people",
  crew: "a",
  participantMay: ["b"],
  state: (key) => `/api/s/${key}`,
  keepalive: (key) => key === "c",
};
const session = (owner: boolean) => ({ user: { id: "u", name: "n", email: "e", owner }, members: [] }) as unknown as Session;

it("a participant may write only the records the wiring allows, an owner writes any", async () => {
  const participant = new ProjectClient<R>(session(false), () => undefined, wiring);
  expect(await participant.put("a", 1)).toBe(false);
  expect(await participant.initialize({ b: 1 }).catch(() => "refused")).toBe("refused");
  const sent = vi.fn();
  vi.stubGlobal("fetch", vi.fn(async (...args: unknown[]) => (sent(...args), Response.json({ credits: 0, revision: 1, revisions: { b: 1 } }))));
  const ok = await participant.put("b", 2);
  vi.unstubAllGlobals();
  expect(ok).toBe(true);
  expect(String(sent.mock.calls[0]![0])).toBe("/api/s/b");
});

it("a quiet initialize that lost the race tells nobody, reads what is there and still fails for its caller", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  const told: (string | undefined)[] = [];
  vi.stubGlobal("setInterval", () => 0);
  vi.stubGlobal("document", { hidden: true, addEventListener: () => {}, removeEventListener: () => {} });
  const unlisten = owner.listen((_keys, message) => told.push(message));
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_input: unknown, init?: RequestInit) =>
      init?.method === "POST"
        ? Response.json({ error: "other", code: "revision_conflict" }, { status: 409 })
        : Response.json({ revision: 2, credits: 0, records: { a: { revision: 1, value: 7 } } }),
    ),
  );
  const refused = await owner.initialize({ a: 1 }, true).catch(() => "refused");
  unlisten();
  vi.unstubAllGlobals();
  expect([refused, owner.read("a"), told.filter(Boolean)]).toEqual(["refused", 7, []]);
});

it("a refused initialize keeps the server's answer as its cause, and another write's refusal does not get into it", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_input: unknown, init?: RequestInit) => {
      if (init?.method === "POST") return Response.json({ error: "Проверьте имя и цель" }, { status: 422 });
      if (init?.method === "PUT") return Response.json({ error: "other" }, { status: 409 });
      return Response.json({ revision: 2, credits: 0, records: {} });
    }),
  );
  const [refused] = await Promise.all([owner.initialize({ a: 1 }).catch((error: Error) => error), owner.put("b", 2)]);
  const queued = await Promise.all([owner.put("b", 3), owner.initialize({ a: 1 }).catch((error: Error) => error)]);
  vi.unstubAllGlobals();
  expect(refused!.message).toBe("The plan was not saved");
  expect(refused!.cause).toMatchObject({ status: 422, message: "Проверьте имя и цель" });
  expect(queued[0]).toBe(false);
  // Queued behind the refused put, it was never sent: it has no answer of its own, and takes none of the put's.
  expect((queued[1] as Error).cause).toBeUndefined();
});

it("§29: a write refused for a revision conflict is told in the interface language from its code, not in the server's text", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  const told: (string | undefined)[] = [];
  vi.stubGlobal("setInterval", () => 0);
  vi.stubGlobal("document", { hidden: true, addEventListener: () => {}, removeEventListener: () => {} });
  const unlisten = owner.listen((_keys, message) => told.push(message));
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: unknown, init?: RequestInit) =>
      init?.method === "PUT"
        ? Response.json({ error: "Данные обновлены другим участником. Проверьте изменения.", code: "revision_conflict" }, { status: 409 })
        : Response.json({ revision: 2, credits: 0, records: {} }),
    ),
  );
  const saved = await owner.put("b", 2);
  unlisten();
  vi.unstubAllGlobals();
  expect(saved).toBe(false);
  // The interface is in English here (no stored choice): the client's own words, not the server's Russian.
  expect(told.filter(Boolean)).toContain("Someone else has updated this. Check the changes.");
  expect(told.some((m) => m?.includes("Данные обновлены"))).toBe(false);
});

it("a write that failed with the server gone gives the screen its records back, with one message", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  const told: [string[], string | undefined][] = [];
  vi.stubGlobal("setInterval", () => 0);
  vi.stubGlobal("document", { hidden: true, addEventListener: () => {}, removeEventListener: () => {} });
  owner.listen((keys, message) => told.push([[...keys], message]));
  vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
  expect(await owner.put("b", 2)).toBe(false);
  vi.unstubAllGlobals();
  expect(told).toEqual([
    [[], undefined],
    [["b"], "The changes are not saved"],
  ]);
  expect(owner.lost).toBe("The connection to the server is lost");
});

it("the lost line is told once and leaves by itself when the server answers", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  const told: (string | undefined)[] = [];
  vi.stubGlobal("setInterval", () => 0);
  vi.stubGlobal("document", { hidden: false, addEventListener: () => {}, removeEventListener: () => {} });
  owner.listen(() => told.push(owner.lost));
  vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
  await owner.refresh();
  await owner.refresh();
  vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 204 })));
  await owner.refresh();
  vi.unstubAllGlobals();
  expect(told).toEqual(["The connection to the server is lost", undefined]);
});

it("people are not asked for while a write is under way", async () => {
  const log = held();
  const { project } = client();
  const write = project.put("b", 2);
  await settle();
  void project.refreshPeople();
  await settle();
  expect(log.map((call) => call.url)).toEqual(["/api/s/b"]);
  log[0]!.answer(saved);
  expect(await write).toBe(true);
});

it("busy while a write or a reread after a refusal is under way; a refused quiet write gives the screen back in silence", async () => {
  const log = held();
  const { project } = client();
  const told: [string[], string | undefined][] = [];
  // Hidden, or listening would read at once.
  vi.stubGlobal("document", { hidden: true, addEventListener: () => {}, removeEventListener: () => {} });
  project.listen((keys, message) => told.push([[...keys], message]));
  expect(project.busy).toBe(false);
  const write = project.put("b", 2, true);
  expect(project.busy).toBe(true);
  await settle();
  log[0]!.answer(refused, 409);
  await settle();
  expect(project.busy).toBe(true);
  log[1]!.answer(unchanged);
  expect(await write).toBe(false);
  expect(project.busy).toBe(false);
  expect(told).toEqual([[["b"], undefined]]);
});

// A new name replaces the session and its cookie. A request that left with the old cookie must not sign anyone out.

/** A server that answers when the test says so; `log` keeps what was asked, in order. */
function held() {
  const log: { url: string; body?: string; answer: (value: unknown, status?: number) => void }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(
      (input: unknown, init?: RequestInit) =>
        new Promise<Response>((done) =>
          log.push({ url: String(input), body: init?.body as string | undefined, answer: (value, status = 200) => done(Response.json(value, { status })) }),
        ),
    ),
  );
  return log;
}
const settle = () => new Promise((done) => setTimeout(done, 0));
const named = (name: string, members: unknown[] = []) => ({ user: { id: "u", name, email: "e", owner: true }, members }) as unknown as Session;
const unchanged = { revision: 1, credits: 0, records: {} };
const saved = { revision: 1, credits: 0 };
const refused = { error: "Нет входа" };
/** A client with a listening screen: what it was told, and how often it was sent to sign in. */
function client() {
  const expired = vi.fn();
  const project = new ProjectClient<R>(named("old"), expired, wiring);
  const told: (string | undefined)[] = [];
  const polls: (() => void)[] = [];
  vi.stubGlobal("setInterval", (run: () => void) => polls.push(run));
  // Listened to while hidden, so that only the test's ticks poll.
  const page = { hidden: true, addEventListener: () => {}, removeEventListener: () => {} };
  vi.stubGlobal("document", page);
  project.listen((_keys, message) => told.push(message));
  page.hidden = false;
  return { project, expired, told, tick: () => polls.forEach((run) => run()) };
}
/** A session change the test ends by hand. */
function renaming() {
  let end = { ok: (_session: Session) => {}, no: (_error: unknown) => {} };
  const change = vi.fn(() => new Promise<Session>((ok, no) => (end = { ok, no })));
  return { change, ok: (session: Session) => end.ok(session), no: (error: unknown) => end.no(error) };
}
afterEach(() => vi.unstubAllGlobals());

it("while the session changes nothing is polled, and polling goes on after it, taken or refused", async () => {
  for (const outcome of ["taken", "refused"] as const) {
    const log = held();
    const { project, tick } = client();
    const rename = renaming();
    const done = project.changeSession(rename.change).then(() => "taken", (error: Error) => error.message);
    await settle();
    tick();
    void project.refresh();
    void project.refreshPeople();
    await settle();
    expect(log).toEqual([]);
    if (outcome === "taken") rename.ok(named("new"));
    else rename.no(Error("Адрес занят"));
    expect(await done).toBe(outcome === "taken" ? "taken" : "Адрес занят");
    expect(project.session.user!.name).toBe(outcome === "taken" ? "new" : "old");
    tick();
    await settle();
    expect(log.map((call) => call.url).sort()).toEqual(["/api/p?since=-1", "/api/people"]);
  }
});

it("what left before the change is dropped: neither its 401 nor its old session counts", async () => {
  for (const [status, people] of [
    [401, refused],
    [200, named("old", [{ id: "someone" }])],
  ] as const) {
    const log = held();
    const { project, expired, told, tick } = client();
    tick();
    await settle();
    const rename = renaming();
    const done = project.changeSession(rename.change);
    await settle();
    const [poll, members] = [log.find((c) => c.url.startsWith("/api/p?"))!, log.find((c) => c.url === "/api/people")!];
    poll.answer(status === 401 ? refused : unchanged, status);
    members.answer(people, status);
    await settle();
    rename.ok(named("new"));
    await done;
    expect(expired).not.toHaveBeenCalled();
    expect(told).toEqual([undefined]); // only the change itself, so that the page shows the new session
    expect(project.session.user!.name).toBe("new");
  }
});

it("an old session answered after the change does not come back", async () => {
  const log = held();
  const { project, tick } = client();
  tick();
  await settle();
  await project.changeSession(async () => named("new"));
  log.find((c) => c.url === "/api/people")!.answer(named("old", [{ id: "someone" }]));
  await settle();
  expect(project.session.user!.name).toBe("new");
});

it("writes made earlier finish before the change, writes made during it are sent after it", async () => {
  const log = held();
  const { project } = client();
  const earlier = project.put("a", 1);
  await settle();
  const rename = renaming();
  const done = project.changeSession(rename.change);
  const during = project.put("b", 2);
  await settle();
  expect(rename.change).not.toHaveBeenCalled();
  expect(log.map((c) => c.url)).toEqual(["/api/s/a"]);
  log[0]!.answer(saved);
  await settle();
  expect(rename.change).toHaveBeenCalledTimes(1);
  expect(log.map((c) => c.url)).toEqual(["/api/s/a"]);
  rename.ok(named("new"));
  await done;
  await settle();
  expect(log.map((c) => c.url)).toEqual(["/api/s/a", "/api/s/b"]);
  log[1]!.answer(saved);
  expect([await earlier, await during]).toEqual([true, true]);
});

it("a real 401 outside a change still leads to sign-in, once", async () => {
  for (const asked of ["poll", "people", "write"] as const) {
    const log = held();
    const { project, expired } = client();
    await project.changeSession(async () => named("new"));
    const run = () => (asked === "poll" ? project.refresh() : asked === "people" ? project.refreshPeople() : project.put("a", 1));
    const first = run();
    const second = asked === "write" ? project.put("b", 2) : run();
    await settle();
    for (const call of log.slice()) call.answer(refused, 401);
    await Promise.all([first, second]);
    expect(expired, asked).toHaveBeenCalledTimes(1);
  }
});

it("a refused change, even with 401, signs nobody out and loses none of the writes behind it", async () => {
  for (const error of [Error("Адрес занят"), new ApiError(401, "Нет входа")]) {
    const log = held();
    const { project, expired, told } = client();
    const rename = renaming();
    const done = project.changeSession(rename.change);
    const writes = [project.put("a", 1), project.put("b", 2)];
    await settle();
    rename.no(error);
    await expect(done).rejects.toBe(error);
    await settle();
    log[0]!.answer(saved);
    await settle();
    log[1]!.answer(saved);
    expect(await Promise.all(writes)).toEqual([true, true]);
    expect(log.map((c) => [c.url, JSON.parse(c.body!).value])).toEqual([
      ["/api/s/a", 1],
      ["/api/s/b", 2],
    ]);
    expect([project.read("a"), project.read("b")]).toEqual([1, 2]);
    expect(expired).not.toHaveBeenCalled();
    expect(told.filter(Boolean)).toEqual([]);
  }
});

it.each([
  ["a receipt that names a value: the client holds what the server stored", { value: 7 }, 7],
  ["a receipt without one: the client keeps what it sent", {}, 2],
])("%s", async (_, receipt, held) => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ credits: 0, revision: 1, ...receipt })));
  expect(await owner.put("b", 2)).toBe(true);
  vi.unstubAllGlobals();
  expect(owner.read("b")).toBe(held);
});

it("what the server stored differently is told to the screen, unless another write waits", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  const told: string[][] = [];
  vi.stubGlobal("setInterval", () => 0);
  vi.stubGlobal("document", { hidden: true, addEventListener: () => {}, removeEventListener: () => {} });
  owner.listen((keys) => told.push([...keys]));
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ credits: 0, revision: 1, value: 7 })));
  await Promise.all([owner.put("b", 2), owner.put("b", 3)]);
  vi.unstubAllGlobals();
  expect(told).toEqual([["b"]]);
});

it("what the server stored differently is told while a write of another record waits", async () => {
  const log = held();
  const { project } = client();
  const told: string[][] = [];
  project.listen((keys) => told.push([...keys]));
  log.length = 0;
  const writes = [project.put("a", 2), project.put("b", 3)];
  await settle();
  log[0]!.answer({ credits: 0, revision: 1, value: 7 });
  await settle();
  log[1]!.answer(saved);
  await Promise.all(writes);
  expect(told).toEqual([["a"]]);
});

it("a poll that hangs is given up, says the line is down, and the next one goes out; one left with the page says nothing", async () => {
  vi.useFakeTimers();
  const page = Object.assign(new EventTarget(), { hidden: false });
  vi.stubGlobal("document", page);
  let asked = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn((input: unknown, init?: RequestInit) => {
      if (String(input).startsWith("/api/p?")) asked++;
      return new Promise((_, no) => init?.signal?.addEventListener("abort", () => no(init.signal!.reason)));
    }),
  );
  const project = new ProjectClient<R>(named("old"), () => undefined, wiring);
  const unlisten = project.listen(() => undefined);
  page.hidden = true;
  page.dispatchEvent(new Event("visibilitychange"));
  await vi.advanceTimersByTimeAsync(2000);
  expect(project.lost).toBeUndefined();
  page.hidden = false;
  page.dispatchEvent(new Event("visibilitychange"));
  expect(asked).toBe(2);
  await vi.advanceTimersByTimeAsync(40_000);
  expect(project.lost).toBe("The connection to the server is lost");
  expect(asked).toBe(3);
  unlisten();
  vi.useRealTimers();
});

it("a batch receipt names only the records the server stored differently", async () => {
  const owner = new ProjectClient<R>(session(true), () => undefined, wiring);
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ credits: 0, revisions: { a: 1, b: 1 }, values: { a: 9 } })));
  await owner.initialize({ a: 1, b: 2 });
  vi.unstubAllGlobals();
  expect([owner.read("a"), owner.read("b")]).toEqual([9, 2]);
});

it("a sign-out that was refused after a write had waited too long for room on the disk leaves the client saving", async () => {
  vi.useFakeTimers();
  allowStorageWrites(/^\/api\/s\/b$/);
  let full = true;
  vi.stubGlobal("fetch", vi.fn(async () => (full ? Response.json({ error: "full" }, { status: 507 }) : Response.json(saved))));
  try {
    const project = new ProjectClient<R>(session(true), () => undefined, wiring);
    const write = project.put("b", 2);
    const idle = project.idle();
    await vi.advanceTimersByTimeAsync(15_000);
    await idle;
    full = false;
    await vi.advanceTimersByTimeAsync(30_000);
    expect(await write).toBe(true);
    expect(await project.put("b", 3)).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});
