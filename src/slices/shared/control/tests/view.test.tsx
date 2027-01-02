import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import {
  createCompanyClockController,
  parseBroadcastPayload,
  parseControlSnapshot,
  type BroadcastPayload,
  type ClockError,
  type ClockTimer,
  type ControlSnapshot,
  type ControlTransport,
  type HostEvents,
  type SyncBus,
} from "../ui/web/clock";
import { ClockDialog, useCompanyClock } from "../ui/web/useCompanyClock";

class FakeTimers {
  private nextId = 1;
  readonly timeouts = new Map<number, () => void>();
  readonly intervals = new Map<number, () => void>();

  readonly api: ClockTimer = {
    setTimeout: (fn) => {
      const id = this.nextId++;
      this.timeouts.set(id, fn);
      return id;
    },
    clearTimeout: (handle) => {
      this.timeouts.delete(handle as number);
    },
    setInterval: (fn) => {
      const id = this.nextId++;
      this.intervals.set(id, fn);
      return id;
    },
    clearInterval: (handle) => {
      this.intervals.delete(handle as number);
    },
  };

  activeCount(): number {
    return this.timeouts.size + this.intervals.size;
  }

  flushTimeouts() {
    const entries = [...this.timeouts.entries()];
    this.timeouts.clear();
    for (const [, fn] of entries) {
      fn();
    }
  }
}

class MemorySyncBus implements SyncBus {
  private readonly listeners = new Set<(payload: BroadcastPayload) => void>();

  post(payload: BroadcastPayload) {
    for (const listener of this.listeners) {
      listener(payload);
    }
  }

  subscribe(handler: (payload: BroadcastPayload) => void) {
    this.listeners.add(handler);
    return () => {
      this.listeners.delete(handler);
    };
  }
}

class FakeHostEvents implements HostEvents {
  hidden = false;
  private readonly listeners = new Set<() => void>();

  isHidden() {
    return this.hidden;
  }

  subscribe(handler: () => void) {
    this.listeners.add(handler);
    return () => {
      this.listeners.delete(handler);
    };
  }

  triggerFocusOrVisible() {
    this.hidden = false;
    for (const listener of this.listeners) {
      listener();
    }
  }
}

class FakeServer {
  paused = false;
  elapsedMs = 0;
  startedAtMs: number | null = null;
  generation = 0;
  statusCalls = 0;
  pauseCalls = 0;
  resumeCalls = 0;

  constructor(private readonly now: () => number) {}

  private currentElapsedMs(): number {
    if (this.paused || this.startedAtMs === null) return this.elapsedMs;
    return this.elapsedMs + Math.max(0, this.now() - this.startedAtMs);
  }

  private snapshot(canControl: boolean): ControlSnapshot {
    const elapsed = this.currentElapsedMs();
    return {
      paused: this.paused,
      elapsedMs: elapsed,
      generation: this.generation,
      canControl,
    };
  }

  transport(canControl: boolean): ControlTransport {
    return {
      status: async () => {
        this.statusCalls += 1;
        if (!this.paused && this.startedAtMs === null) {
          this.startedAtMs = this.now();
        }
        return this.snapshot(canControl);
      },
      pause: async (gen) => {
        this.pauseCalls += 1;
        if (!canControl) throw new ApiError(403, "Forbidden");
        if (gen !== this.generation || this.paused) throw new ApiError(409, "Stale generation");
        this.elapsedMs = this.currentElapsedMs();
        this.startedAtMs = null;
        this.paused = true;
        this.generation += 1;
        return this.snapshot(canControl);
      },
      resume: async (gen) => {
        this.resumeCalls += 1;
        if (!canControl) throw new ApiError(403, "Forbidden");
        if (gen !== this.generation || !this.paused) throw new ApiError(409, "Stale generation");
        this.paused = false;
        this.startedAtMs = this.now();
        this.generation += 1;
        return this.snapshot(canControl);
      },
    };
  }
}

async function flushMicrotasks() {
  for (let i = 0; i < 6; i += 1) {
    await Promise.resolve();
  }
}

describe("company clock controller behavior", () => {
  it("clicking stop only prompts, cancel does nothing, confirm freezes server and sibling tab immediately", async () => {
    let clockMs = 100_000;
    const now = () => clockMs;
    const server = new FakeServer(now);
    const syncBus = new MemorySyncBus();
    const timersA = new FakeTimers();
    const timersB = new FakeTimers();
    const hostA = new FakeHostEvents();
    const hostB = new FakeHostEvents();

    const tabA = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0 },
      { now, transport: server.transport(true), syncBus, timers: timersA.api, hostEvents: hostA },
    );
    const tabB = createCompanyClockController(
      { hosted: true, owner: false, initialElapsed: 0 },
      { now, transport: server.transport(false), syncBus, timers: timersB.api, hostEvents: hostB },
    );
    await flushMicrotasks();

    expect(tabA.getState().ready).toBe(true);
    expect(tabB.getState().ready).toBe(true);

    // Advance wall clock 12s while running
    clockMs += 12_000;
    timersA.flushTimeouts();
    timersB.flushTimeouts();
    expect(tabA.getState().seconds).toBe(12);
    expect(tabB.getState().seconds).toBe(12);

    // Clicking stop opens modal only, does not pause or call server
    tabA.request(true);
    expect(tabA.getState().confirmOpen).toBe(true);
    expect(tabA.getState().paused).toBe(false);
    expect(server.pauseCalls).toBe(0);

    // Cancel closes modal and keeps work running
    tabA.cancelPause();
    expect(tabA.getState().confirmOpen).toBe(false);
    expect(tabA.getState().paused).toBe(false);
    expect(server.pauseCalls).toBe(0);

    // Confirm pauses server and freezes both tabs immediately via sync bus
    clockMs += 3_000;
    tabA.request(true);
    await tabA.confirmPause();
    expect(server.pauseCalls).toBe(1);
    expect(tabA.getState()).toMatchObject({
      paused: true,
      seconds: 15,
      confirmOpen: false,
      busy: false,
      error: null,
    });
    expect(tabB.getState()).toMatchObject({ paused: true, seconds: 15 });
    // Tick timers stop while paused
    expect(timersA.timeouts.size).toBe(0);
    expect(timersB.timeouts.size).toBe(0);

    // Clean disposal leaves zero timers behind
    tabA.dispose();
    tabB.dispose();
    expect(timersA.activeCount()).toBe(0);
    expect(timersB.activeCount()).toBe(0);
  });

  it("uses wall-clock time across tab switch, never unpauses on visibility, and resumes explicitly without catch-up", async () => {
    let clockMs = 50_000;
    const now = () => clockMs;
    const server = new FakeServer(now);
    const syncBus = new MemorySyncBus();
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0 },
      { now, transport: server.transport(true), syncBus, timers: timers.api, hostEvents: host },
    );
    await flushMicrotasks();

    // Switching away does not pause; 90s pass with zero frame/tick updates
    host.hidden = true;
    clockMs += 90_000;
    expect(ctrl.getState().paused).toBe(false);

    // Returning to tab immediately reflects 90s wall-clock elapsed and reconciles quickly
    const statusBeforeFocus = server.statusCalls;
    host.triggerFocusOrVisible();
    expect(ctrl.getState().seconds).toBe(90);
    await flushMicrotasks();
    expect(server.statusCalls).toBe(statusBeforeFocus + 1);
    expect(ctrl.getState().paused).toBe(false);

    // Explicitly pause
    ctrl.request(true);
    await ctrl.confirmPause();
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Switching tabs and waiting 5 minutes NEVER unpauses
    host.hidden = true;
    clockMs += 300_000;
    host.triggerFocusOrVisible();
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Explicit resume continues from 90s without catching up the 5 paused minutes
    ctrl.request(false);
    await flushMicrotasks();
    expect(server.resumeCalls).toBe(1);
    expect(ctrl.getState()).toMatchObject({ paused: false, seconds: 90 });

    clockMs += 7_000;
    timers.flushTimeouts();
    expect(ctrl.getState().seconds).toBe(97);

    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("blocks non-owner and external sessions from opening modal or mutating", async () => {
    const clockMs = 10_000;
    const server = new FakeServer(() => clockMs);
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    // External owner: client owner=true, server canControl=false
    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 300 },
      {
        now: () => clockMs,
        transport: server.transport(false),
        syncBus: new MemorySyncBus(),
        timers: timers.api,
        hostEvents: host,
      },
    );
    await flushMicrotasks();

    ctrl.request(true);
    expect(ctrl.getState().confirmOpen).toBe(false);
    expect(server.pauseCalls).toBe(0);

    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("reconciles on 409 stale generation conflict", async () => {
    const clockMs = 10_000;
    const server = new FakeServer(() => clockMs);
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0 },
      {
        now: () => clockMs,
        transport: server.transport(true),
        syncBus: new MemorySyncBus(),
        timers: timers.api,
        hostEvents: host,
      },
    );
    await flushMicrotasks();

    // Another tab paused and resumed without reaching this tab's sync bus
    server.elapsedMs = 50_000;
    server.generation = 2;

    ctrl.request(true);
    await ctrl.confirmPause();
    expect(ctrl.getState().error).toBe("conflict");
    expect(ctrl.getState().confirmOpen).toBe(true);
    expect(ctrl.getState().seconds).toBe(50);

    // Retry with reconciled generation succeeds
    await ctrl.confirmPause();
    expect(ctrl.getState()).toMatchObject({ paused: true, confirmOpen: false, error: null });

    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("supports unhosted mode and StrictMode restart cycle without leaking timers", async () => {
    let clockMs = 1_000;
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    const ctrl = createCompanyClockController(
      { hosted: false, owner: true, initialElapsed: 60 },
      {
        now: () => clockMs,
        syncBus: new MemorySyncBus(),
        timers: timers.api,
        hostEvents: host,
        autoStart: false,
      },
    );
    expect(timers.activeCount()).toBe(0);

    // StrictMode mount -> cleanup -> remount
    ctrl.start();
    expect(timers.activeCount()).toBe(1);
    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
    ctrl.start();
    expect(ctrl.getState().ready).toBe(true);

    clockMs += 5_000;
    timers.flushTimeouts();
    expect(ctrl.getState().seconds).toBe(65);

    ctrl.request(true);
    expect(ctrl.getState().confirmOpen).toBe(true);
    await ctrl.confirmPause();
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 65, confirmOpen: false });
    expect(timers.activeCount()).toBe(0);

    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("defers reads, writes, and timers while started=false and transitions false->true without losing subscribers", async () => {
    let clockMs = 100_000;
    const now = () => clockMs;
    const server = new FakeServer(now);
    const syncBus = new MemorySyncBus();
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0, started: false },
      {
        now,
        transport: server.transport(true),
        syncBus,
        timers: timers.api,
        hostEvents: host,
        autoStart: false,
      },
    );

    // Subscribing before start/started=true triggers zero reads, writes, or timers
    let notifications = 0;
    const unsubscribe = ctrl.subscribe(() => {
      notifications += 1;
    });
    ctrl.start();
    await flushMicrotasks();

    expect(timers.activeCount()).toBe(0);
    expect(server.statusCalls).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, seconds: 0, canControl: false });

    // 3m27s pass before onboarding finishes; focus/sync/reconcile/request are all ignored
    clockMs += 207_000;
    host.triggerFocusOrVisible();
    syncBus.post({ paused: false, elapsedMs: 99_000, generation: 1 });
    await ctrl.reconcile();
    ctrl.request(true);
    await flushMicrotasks();

    expect(timers.activeCount()).toBe(0);
    expect(server.statusCalls).toBe(0);
    expect(server.pauseCalls).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, seconds: 0, confirmOpen: false });
    expect(notifications).toBe(0);

    // Transition started false -> true initializes clock at 0 and notifies existing subscriber
    ctrl.updateOptions({ owner: true, started: true });
    await flushMicrotasks();

    expect(server.statusCalls).toBe(1);
    expect(ctrl.getState()).toMatchObject({ ready: true, seconds: 0, paused: false, canControl: true });
    expect(notifications).toBeGreaterThan(0);

    const beforeTick = notifications;
    clockMs += 4_000;
    timers.flushTimeouts();
    expect(ctrl.getState().seconds).toBe(4);
    expect(notifications).toBeGreaterThan(beforeTick);

    // Transition started true -> false tears down timers cleanly
    ctrl.updateOptions({ owner: true, started: false });
    expect(timers.activeCount()).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, canControl: false });

    unsubscribe();
    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("starts the unhosted wall-clock only with started=true, without back-counting", async () => {
    let clockMs = 10_000;
    const timers = new FakeTimers();
    const ctrl = createCompanyClockController(
      { hosted: false, owner: true, initialElapsed: 0, started: false },
      { now: () => clockMs, syncBus: new MemorySyncBus(), timers: timers.api, hostEvents: new FakeHostEvents() },
    );

    clockMs += 207_000;
    expect(timers.activeCount()).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, seconds: 0 });

    ctrl.updateOptions({ owner: true, started: true });
    expect(ctrl.getState()).toMatchObject({ ready: true, seconds: 0 });

    clockMs += 5_000;
    timers.flushTimeouts();
    expect(ctrl.getState().seconds).toBe(5);

    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("ignores late responses, stale generations, and broadcasts that would cause late unpause", async () => {
    let clockMs = 50_000;
    const now = () => clockMs;
    const syncBus = new MemorySyncBus();
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    let resolveResume!: (snap: ControlSnapshot) => void;
    let resolveLateStatus!: (snap: ControlSnapshot) => void;
    let statusCalls = 0;

    const transport: ControlTransport = {
      status: () => {
        statusCalls += 1;
        if (statusCalls === 1) {
          return Promise.resolve({
            paused: true,
            elapsedMs: 0,
            generation: 1,
            canControl: true,
          });
        }
        return new Promise((resolve) => {
          resolveLateStatus = resolve;
        });
      },
      pause: async (gen) => ({
        paused: true,
        elapsedMs: 10_000,
        generation: gen + 1,
        canControl: true,
      }),
      resume: () =>
        new Promise((resolve) => {
          resolveResume = resolve;
        }),
    };

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0, started: true },
      { now, transport, syncBus, timers: timers.api, hostEvents: host },
    );
    await flushMicrotasks();

    // A resume is on its way while another tab has resumed and paused again (gen 3)
    ctrl.request(false);
    syncBus.post({ paused: true, elapsedMs: 90_000, generation: 3 });

    // Its late answer (gen 2, paused=false) must NOT unpause or regress the generation
    resolveResume({
      paused: false,
      elapsedMs: 90_000,
      generation: 2,
      canControl: true,
    });
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90, busy: false });

    // Stale and same-generation broadcasts must NOT unpause
    syncBus.post({ paused: false, elapsedMs: 95_000, generation: 2 });
    syncBus.post({ paused: false, elapsedMs: 95_000, generation: 3 });
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Pending status started before started=false must be ignored if it resolves late
    void ctrl.reconcile();
    ctrl.updateOptions({ owner: true, started: false });
    resolveLateStatus({
      paused: false,
      elapsedMs: 99_000,
      generation: 4,
      canControl: true,
    });
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ ready: false, canControl: false });
    expect(timers.activeCount()).toBe(0);

    ctrl.dispose();
  });

  it("validates snapshots and broadcasts", () => {
    expect(
      parseControlSnapshot({
        paused: false,
        elapsedMs: 12300,
        generation: 1,
        canControl: true,
      }).elapsedMs,
    ).toBe(12300);
    expect(() => parseControlSnapshot({ paused: "no" })).toThrow();
    expect(parseBroadcastPayload({ paused: true })).toBeNull();
  });
});

describe("a request the server never answers", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  /** The real transport over a fetch that can hang: a hung request ends only when its term does. */
  async function network(paused: boolean) {
    const terms: AbortController[] = [];
    vi.spyOn(AbortSignal, "timeout").mockImplementation(() => {
      const term = new AbortController();
      terms.push(term);
      return term.signal;
    });
    const net = { hung: false, reads: 0 };
    vi.stubGlobal("fetch", (_path: string, init: RequestInit) => {
      if (init.method === "GET") net.reads += 1;
      if (net.hung) {
        return new Promise((_, reject) => {
          init.signal?.addEventListener("abort", () => reject(new DOMException("late", "TimeoutError")));
        });
      }
      return Promise.resolve(Response.json({ paused, elapsedMs: 0, generation: 1, canControl: true }));
    });
    const timers = new FakeTimers();
    let clockMs = 100_000;
    const settled = () => new Promise<void>((done) => setTimeout(done, 0));
    const start = () =>
      createCompanyClockController(
        { hosted: true, owner: true, initialElapsed: 0 },
        { now: () => clockMs, syncBus: new MemorySyncBus(), timers: timers.api, hostEvents: new FakeHostEvents() },
      );
    return {
      net,
      start,
      settled,
      expire: () => terms.forEach((term) => term.abort()),
      async tick() {
        clockMs += 5_000;
        for (const poll of timers.intervals.values()) poll();
        await settled();
      },
    };
  }

  it.each([
    ["pause", true],
    ["resume", false],
  ])("a %s ends after its term with an unknown outcome", async (_name, wantPause) => {
    const s = await network(!wantPause);
    const ctrl = s.start();
    await s.settled();
    s.net.hung = true;
    ctrl.request(wantPause);
    if (wantPause) void ctrl.confirmPause();
    await s.settled();
    expect(ctrl.getState().busy).toBe(true);
    s.expire(); // the change
    await s.settled();
    s.expire(); // the read that explains it
    await s.settled();
    expect(ctrl.getState()).toMatchObject({ busy: false, error: "connection", outcomeUnknown: true });
    ctrl.dispose();
  });

  it("a poll does not cut a slow read short, and a hung read ends after its term", async () => {
    const s = await network(true);
    s.net.hung = true;
    const ctrl = s.start();
    await s.tick();
    await s.tick();
    expect(s.net.reads).toBe(1);
    s.expire();
    await s.settled();
    s.net.hung = false;
    await s.tick();
    expect(ctrl.getState()).toMatchObject({ ready: true, paused: true });
    ctrl.dispose();
  });
});

describe("localized pause confirmation modal", () => {
  it("renders English by default and supports RU and pt-BR", () => {
    const en = renderToStaticMarkup(
      <ClockDialog
        state={{ confirmOpen: true, busy: false, error: null, outcomeUnknown: false, canControl: true }}
        onCancel={() => {}}
        onConfirm={() => {}}
        onRetry={() => {}}
      />,
    );
    expect(en).toContain("<dialog");
    expect(en).toContain("Pause all work on the ship?");
    expect(en).toContain("Cancel");
    expect(en).toContain("Pause work");

    const ru = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <ClockDialog
          state={{ confirmOpen: true, busy: true, error: "conflict", outcomeUnknown: false, canControl: true }}
          onCancel={() => {}}
          onConfirm={() => {}}
          onRetry={() => {}}
        />
      </LocaleProvider>,
    );
    expect(ru).toContain("Приостановить всю работу на корабле?");
    expect(ru).toContain("Отмена");
    expect(ru).toContain("Остановка…");
    expect(ru).toContain('role="alert"');

    const pt = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <ClockDialog
          state={{ confirmOpen: true, busy: false, error: "connection", outcomeUnknown: false, canControl: true }}
          onCancel={() => {}}
          onConfirm={() => {}}
          onRetry={() => {}}
        />
      </LocaleProvider>,
    );
    expect(pt).toContain("Pausar todo o trabalho da nave?");
    expect(pt).toContain("Cancelar");
    expect(pt).toContain("Pausar trabalho");
    expect(pt).toContain('role="alert"');

    // Hook SSR snapshot with started=false renders inert unready state without side effects
    function Probe({ started }: { started?: boolean }) {
      const clock = useCompanyClock({ hosted: true, owner: true, initialElapsed: 0, started });
      const seconds = clock.useSeconds();
      return <span>{`${clock.canControl}:${seconds}:${clock.paused}`}</span>;
    }
    expect(renderToStaticMarkup(<Probe started={false} />)).toBe("<span>false:0:false</span>");
  });
});

describe("who may press pause (F75: only the owner the server lets control)", () => {
  // The host must show the pause and resume actions from the server's decision, not from `owner`:
  // a remote owner is an owner but may not control the pause, and a button that does nothing is not allowed.
  function Control({ hosted, owner }: { hosted: boolean; owner: boolean }) {
    const clock = useCompanyClock({ hosted, owner, initialElapsed: 0 });
    return <span>{String(clock.canControl)}</span>;
  }

  it("exposes canControl: false until the server allows it, and never for a non-owner", () => {
    // Hosted: before the server answered (and for a remote owner, whose snapshot says canControl:false).
    expect(renderToStaticMarkup(<Control hosted owner />)).toBe("<span>false</span>");
    expect(renderToStaticMarkup(<Control hosted owner={false} />)).toBe("<span>false</span>");
    // Unhosted preview: the local owner controls the local clock.
    expect(renderToStaticMarkup(<Control hosted={false} owner />)).toBe("<span>true</span>");
    expect(renderToStaticMarkup(<Control hosted={false} owner={false} />)).toBe("<span>false</span>");
    // The remote owner after the snapshot (server canControl:false) is covered at the controller level by
    // "blocks non-owner and external sessions from opening modal or mutating".
  });
});

it("a tick draws what reads the seconds, not the one who holds the clock", async () => {
  vi.useFakeTimers();
  // There is no DOM here: components that draw nothing need only a place for React to stand on.
  const page = { nodeType: 9, addEventListener() {} };
  vi.stubGlobal("window", { HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot({ nodeType: 1, nodeName: "DIV", tagName: "DIV", namespaceURI: "http://www.w3.org/1999/xhtml", ownerDocument: page, addEventListener() {} } as unknown as Element);
  let held = 0;
  const shown: number[] = [];
  function Seconds({ useSeconds }: { useSeconds: () => number }) {
    shown.push(useSeconds());
    return null;
  }
  function Holder() {
    const clock = useCompanyClock({ hosted: false, owner: true, initialElapsed: 0 });
    held++;
    return <Seconds useSeconds={clock.useSeconds} />;
  }
  await act(async () => root.render(<Holder />));
  const drawn = held;
  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(shown.at(-1)).toBe(3);
  expect(held).toBe(drawn);
  await act(async () => root.unmount());
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

// A pause or a resume that did not go through says what is with the pause, why, and can be tried again. The state
// on the screen is the server's: it is read after any failure.
const offline = () => {
  throw new TypeError("Failed to fetch");
};
const answers = (status: number) => () => {
  throw new ApiError(status, "Отказ");
};

/** A controller over the fake server whose requests can fail, lose their answer or wait. */
async function scene(wantPause: boolean) {
  let clockMs = 100_000;
  const server = new FakeServer(() => clockMs);
  server.paused = !wantPause;
  const base = server.transport(true);
  const fail: {
    mutation: (() => unknown) | null;
    lost: boolean;
    status: boolean;
    /** The status says that this session may not control the pause any more. */
    revoked: boolean;
    gate: Promise<void> | null;
    statusGate: Promise<void> | null;
  } = { mutation: null, lost: false, status: false, revoked: false, gate: null, statusGate: null };
  let asked = 0;
  async function mutate(call: () => Promise<ControlSnapshot>): Promise<ControlSnapshot> {
    asked += 1;
    await fail.gate;
    if (fail.mutation) fail.mutation();
    const answer = await call();
    if (fail.lost) offline();
    return answer;
  }
  const transport: ControlTransport = {
    ...base,
    status: async (signal) => {
      await fail.statusGate;
      if (fail.status) offline();
      const answer = await base.status(signal);
      return fail.revoked ? { ...answer, canControl: false } : answer;
    },
    pause: (generation) => mutate(() => base.pause(generation)),
    resume: (generation) => mutate(() => base.resume(generation)),
  };
  const host = new FakeHostEvents();
  const bus = new MemorySyncBus();
  const ctrl = createCompanyClockController(
    { hosted: true, owner: true, initialElapsed: 0 },
    { now: () => clockMs, transport, syncBus: bus, timers: new FakeTimers().api, hostEvents: host },
  );
  const settled = () => new Promise<void>((done) => setTimeout(done, 0));
  await settled();
  /** The click that asks, and the click that asks again. */
  async function ask() {
    if (wantPause) {
      if (!ctrl.getState().confirmOpen) ctrl.request(true);
      await ctrl.confirmPause();
    } else {
      ctrl.request(false);
      await settled();
    }
  }
  return {
    server,
    ctrl,
    fail,
    bus,
    host,
    settled,
    ask,
    asked: () => asked,
    later: () => (clockMs += 1_000),
    /** Somebody else makes the pause what is asked here, or takes it back. */
    otherSets(paused: boolean) {
      server.paused = paused;
      server.generation += 1;
    },
  };
}

function markup(state: Parameters<typeof ClockDialog>[0]["state"], locale: "en" | "ru" | "pt-BR" = "en") {
  return renderToStaticMarkup(
    <LocaleProvider initial={locale}>
      <ClockDialog state={state} onCancel={() => {}} onConfirm={() => {}} onRetry={() => {}} />
    </LocaleProvider>,
  );
}

const causes: [string, () => unknown, ClockError][] = [
  ["a full disk", answers(507), "storage"],
  ["a server error", answers(500), "server"],
  ["an answer of no shape", () => parseControlSnapshot({}), "server"],
  ["a success without a body", answers(200), "server"],
  ["a lost connection", offline, "connection"],
  ["a refusal", answers(403), "refused"],
];

describe.each([
  ["pause", true],
  ["resume", false],
])("a %s that did not go through", (_name, wantPause) => {
  it.each(causes)("after %s says why, keeps the state and can be tried again", async (_cause, thrown, reason) => {
    const s = await scene(wantPause);
    s.fail.mutation = thrown;
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({
      error: reason,
      busy: false,
      paused: !wantPause,
      outcomeUnknown: false,
    });
    s.fail.mutation = null;
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: null, paused: wantPause, confirmOpen: false });
    s.ctrl.dispose();
  });

  it.each([false, true])("offers to try again only while the server lets control: %s", async (allowed) => {
    const s = await scene(wantPause);
    s.fail.mutation = answers(403);
    s.fail.revoked = !allowed;
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: "refused", canControl: allowed, busy: false });
    const html = markup(s.ctrl.getState());
    expect(html).toContain("The server refused the action.");
    const [close, again] = html.match(/<button[^>]*>/g) ?? [];
    expect(close).not.toContain('disabled=""');
    expect(again?.includes('disabled=""')).toBe(!allowed);
    s.ctrl.cancelPause();
    expect(markup(s.ctrl.getState())).toBe("");
    s.ctrl.dispose();
  });

  it("is no error when the server did it and only the answer was lost", async () => {
    const s = await scene(wantPause);
    s.fail.lost = true;
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: null, paused: wantPause, confirmOpen: false, busy: false });
    expect(markup(s.ctrl.getState())).toBe("");
    s.ctrl.dispose();
  });

  it("claims nothing about the pause when the state cannot be read after a lost connection", async () => {
    const s = await scene(wantPause);
    s.fail.mutation = offline;
    s.fail.status = true;
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: "connection", paused: !wantPause, outcomeUnknown: true });
    const html = markup(s.ctrl.getState());
    expect(html).toContain("No answer from the server.");
    expect(html).not.toContain("Work was not paused.");
    expect(html).not.toContain("Work is still paused.");
    s.ctrl.dispose();
  });

  it("is not told off its read of the state by a focus or a poll meanwhile", async () => {
    const s = await scene(wantPause);
    let answer = () => {};
    s.fail.statusGate = new Promise<void>((done) => (answer = done));
    s.fail.mutation = offline;
    const asking = s.ask();
    await s.settled();
    s.later();
    s.host.triggerFocusOrVisible();
    answer();
    await asking;
    await s.settled();
    expect(s.ctrl.getState()).toMatchObject({ error: "connection", outcomeUnknown: false, busy: false });
    s.ctrl.dispose();
  });
});

describe("the window of a resume that did not go through", () => {
  it("shows the server's state though its number went back: a pause the disk did not take is gone after a restart", async () => {
    const server = new FakeServer(() => 0);
    server.generation = 1;
    server.paused = true;
    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0 },
      { transport: server.transport(true), now: () => 0, timers: new FakeTimers().api, hostEvents: new FakeHostEvents(), syncBus: new MemorySyncBus() },
    );
    await flushMicrotasks();
    server.generation = 0;
    server.paused = false;
    ctrl.request(false);
    await flushMicrotasks();
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ paused: false, error: null, busy: false });
    ctrl.dispose();
  });

  it("shows it to a window nobody touched as well, at its next look", async () => {
    const server = new FakeServer(() => 0);
    server.generation = 1;
    server.paused = true;
    const host = new FakeHostEvents();
    let time = 0;
    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 0 },
      { transport: server.transport(true), now: () => time, timers: new FakeTimers().api, hostEvents: host, syncBus: new MemorySyncBus() },
    );
    await flushMicrotasks();
    expect(ctrl.getState().paused).toBe(true);
    server.generation = 0;
    server.paused = false;
    time = 60_000;
    host.triggerFocusOrVisible();
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ paused: false, ready: true });
    ctrl.dispose();
  });

  async function failed() {
    const s = await scene(false);
    s.fail.mutation = answers(500);
    await s.ask();
    s.fail.mutation = null;
    return s;
  }

  it("is a conflict while the pause stays, and nothing when somebody else took it off", async () => {
    const s = await scene(false);
    s.fail.mutation = answers(409);
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: "conflict", paused: true });
    s.fail.mutation = null;
    s.otherSets(false);
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: null, paused: false });
    s.ctrl.dispose();
  });

  it("stays with its reason while it is tried again, and a second click asks nothing", async () => {
    const s = await failed();
    let answer = () => {};
    s.fail.gate = new Promise<void>((done) => (answer = done));
    await s.ask();
    expect(s.ctrl.getState()).toMatchObject({ error: "server", busy: true, paused: true });
    const html = markup(s.ctrl.getState());
    expect(html).toContain("Server error.");
    expect(html.match(/<button[^>]*disabled=""/g)).toHaveLength(2);
    await s.ask();
    expect(s.asked()).toBe(2);
    answer();
    await s.settled();
    expect(s.ctrl.getState()).toMatchObject({ error: null, busy: false, paused: false });
    expect(markup(s.ctrl.getState())).toBe("");
    s.ctrl.dispose();
  });

  it("closes by itself when the pause is taken off elsewhere: a poll or another tab", async () => {
    const polled = await failed();
    polled.otherSets(false);
    await polled.ctrl.reconcile();
    expect(polled.ctrl.getState()).toMatchObject({ error: null, paused: false });
    polled.ctrl.dispose();

    const told = await failed();
    told.bus.post({ paused: false, elapsedMs: 0, generation: 99 });
    expect(told.ctrl.getState()).toMatchObject({ error: null, paused: false });
    told.ctrl.dispose();
  });

  it("is closed by the same call as the window of the pause", async () => {
    const s = await failed();
    s.ctrl.cancelPause();
    expect(s.ctrl.getState()).toMatchObject({ error: null, paused: true });
    expect(markup(s.ctrl.getState())).toBe("");
    s.ctrl.dispose();
  });
});

describe("the words of a pause or a resume that did not go through", () => {
  const words = {
    en: {
      notPaused: "Work was not paused.",
      stillPaused: "Work is still paused.",
      retry: "Try again",
      close: "Close",
      storage: "The project is out of space. Free some and try again.",
      server: "Server error. Try again.",
      refused: "The server refused the action. Reload the page and try again.",
      connection: "No answer from the server. Check the connection and try again.",
      conflict: "The state changed in another tab. Check and try again.",
    },
    ru: {
      notPaused: "Работа не остановлена.",
      stillPaused: "Работа всё ещё на паузе.",
      retry: "Повторить",
      close: "Закрыть",
      storage: "В проекте нет места. Освободите и повторите.",
      server: "Ошибка сервера. Повторите.",
      refused: "Сервер отклонил действие. Обновите страницу и повторите.",
      connection: "Нет ответа от сервера. Проверьте соединение и повторите.",
      conflict: "Состояние изменилось в другой вкладке. Проверьте и повторите.",
    },
    "pt-BR": {
      notPaused: "O trabalho não foi pausado.",
      stillPaused: "O trabalho continua pausado.",
      retry: "Tentar novamente",
      close: "Fechar",
      storage: "O projeto está sem espaço. Libere e tente de novo.",
      server: "Erro no servidor. Tente de novo.",
      refused: "O servidor recusou a ação. Recarregue a página e tente novamente.",
      connection: "O servidor não respondeu. Verifique a conexão e tente novamente.",
      conflict: "O estado mudou em outra aba. Confira e tente de novo.",
    },
  };

  it.each(["en", "ru", "pt-BR"] as const)("says what is with the pause and then why, in %s", (locale) => {
    const t = words[locale];
    for (const reason of ["storage", "server", "refused", "connection", "conflict"] as const) {
      for (const pausing of [true, false]) {
        const state = { confirmOpen: pausing, busy: false, error: reason, outcomeUnknown: false, canControl: true };
        const html = markup(state, locale);
        expect(html).toContain('role="alert"');
        expect(html).toContain(`${pausing ? t.notPaused : t.stillPaused} ${t[reason]}`);
        if (!pausing) {
          expect(html).toContain("<dialog");
          expect(html).toContain(t.retry);
          expect(html).toContain(t.close);
        }
        if (reason === "storage" || reason === "server") expect(html).not.toMatch(/connection|соединени|conex/i);
      }
    }
  });
});
