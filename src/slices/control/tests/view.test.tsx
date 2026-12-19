import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import {
  createCompanyClockController,
  formatClock,
  parseBroadcastPayload,
  parseControlSnapshot,
  type BroadcastPayload,
  type ClockTimer,
  type ControlSnapshot,
  type ControlTransport,
  type HostEvents,
  type SyncBus,
} from "../ui/web/clock";
import { PauseDialog, useCompanyClock } from "../ui/web/view";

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
  imported = false;
  statusCalls = 0;
  pauseCalls = 0;
  resumeCalls = 0;
  importCalls = 0;

  constructor(private readonly now: () => number) {}

  private currentElapsedMs(): number {
    if (this.paused || this.startedAtMs === null) return this.elapsedMs;
    return this.elapsedMs + Math.max(0, this.now() - this.startedAtMs);
  }

  private snapshot(canControl: boolean): ControlSnapshot {
    const elapsed = this.currentElapsedMs();
    return {
      paused: this.paused,
      seconds: Math.floor(elapsed / 1000),
      elapsedMs: elapsed,
      generation: this.generation,
      serverNowMs: this.now(),
      imported: this.imported,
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
      importSeconds: async (gen, seconds) => {
        this.importCalls += 1;
        if (!canControl) throw new ApiError(403, "Forbidden");
        if (gen !== this.generation || this.imported || this.paused) {
          throw new ApiError(409, "Already imported");
        }
        this.elapsedMs = Math.max(this.currentElapsedMs(), seconds * 1000);
        this.startedAtMs = this.now();
        this.imported = true;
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

  it("imports legacy initialElapsed once for local owner and never repeats", async () => {
    let clockMs = 20_000;
    const now = () => clockMs;
    const server = new FakeServer(now);
    const syncBus = new MemorySyncBus();
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 420.9 },
      { now, transport: server.transport(true), syncBus, timers: timers.api, hostEvents: host },
    );
    await flushMicrotasks();

    expect(server.importCalls).toBe(1);
    expect(ctrl.getState().seconds).toBe(420);

    // Updating options or reconciling never triggers a second import
    ctrl.updateOptions({ hosted: true, owner: true, initialElapsed: 999 });
    clockMs += 2_000;
    await ctrl.reconcile();
    await flushMicrotasks();
    expect(server.importCalls).toBe(1);
    expect(ctrl.getState().seconds).toBe(422);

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

    expect(server.importCalls).toBe(0);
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

    // Another tab advances generation without reaching this tab's sync bus
    await server.transport(true).importSeconds(0, 50);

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
    expect(server.importCalls).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, seconds: 0, canControl: false });

    // 3m27s pass before onboarding finishes; focus/sync/reconcile/request are all ignored
    clockMs += 207_000;
    host.triggerFocusOrVisible();
    syncBus.post({ paused: false, elapsedMs: 99_000, generation: 1, imported: false, sentAtMs: clockMs });
    await ctrl.reconcile();
    ctrl.request(true);
    await flushMicrotasks();

    expect(timers.activeCount()).toBe(0);
    expect(server.statusCalls).toBe(0);
    expect(server.pauseCalls).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, seconds: 0, confirmOpen: false });
    expect(notifications).toBe(0);

    // Transition started false -> true initializes clock at 0 and notifies existing subscriber
    ctrl.updateOptions({ hosted: true, owner: true, initialElapsed: 0, started: true });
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
    ctrl.updateOptions({ hosted: true, owner: true, initialElapsed: 0, started: false });
    expect(timers.activeCount()).toBe(0);
    expect(ctrl.getState()).toMatchObject({ ready: false, canControl: false });

    unsubscribe();
    ctrl.dispose();
    expect(timers.activeCount()).toBe(0);
  });

  it("defers legacy import and unhosted wall-clock until started=true without back-counting", async () => {
    let clockMs = 10_000;
    const now = () => clockMs;
    const server = new FakeServer(now);
    const hostedTimers = new FakeTimers();
    const hostedCtrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 180, started: false },
      {
        now,
        transport: server.transport(true),
        syncBus: new MemorySyncBus(),
        timers: hostedTimers.api,
        hostEvents: new FakeHostEvents(),
      },
    );

    const unhostedTimers = new FakeTimers();
    const unhostedCtrl = createCompanyClockController(
      { hosted: false, owner: true, initialElapsed: 0, started: false },
      {
        now,
        syncBus: new MemorySyncBus(),
        timers: unhostedTimers.api,
        hostEvents: new FakeHostEvents(),
      },
    );

    // 3m27s idle while unstarted
    clockMs += 207_000;
    await flushMicrotasks();
    expect(server.statusCalls).toBe(0);
    expect(server.importCalls).toBe(0);
    expect(hostedTimers.activeCount()).toBe(0);
    expect(unhostedTimers.activeCount()).toBe(0);
    expect(unhostedCtrl.getState()).toMatchObject({ ready: false, seconds: 0 });

    // Enabling started=true runs legacy import once (180s, not 207s) and starts unhosted at 0s
    hostedCtrl.updateOptions({ hosted: true, owner: true, initialElapsed: 180, started: true });
    unhostedCtrl.updateOptions({ hosted: false, owner: true, initialElapsed: 0, started: true });
    await flushMicrotasks();

    expect(server.statusCalls).toBe(1);
    expect(server.importCalls).toBe(1);
    expect(hostedCtrl.getState()).toMatchObject({ ready: true, seconds: 180 });
    expect(unhostedCtrl.getState()).toMatchObject({ ready: true, seconds: 0 });

    clockMs += 5_000;
    unhostedTimers.flushTimeouts();
    expect(unhostedCtrl.getState().seconds).toBe(5);

    hostedCtrl.dispose();
    unhostedCtrl.dispose();
    expect(hostedTimers.activeCount()).toBe(0);
    expect(unhostedTimers.activeCount()).toBe(0);
  });

  it("ignores late responses, stale generations, and broadcasts that would cause late unpause", async () => {
    let clockMs = 50_000;
    const now = () => clockMs;
    const syncBus = new MemorySyncBus();
    const timers = new FakeTimers();
    const host = new FakeHostEvents();

    let resolveImport!: (snap: ControlSnapshot) => void;
    let resolveLateStatus!: (snap: ControlSnapshot) => void;
    let statusCalls = 0;

    const transport: ControlTransport = {
      status: () => {
        statusCalls += 1;
        if (statusCalls === 1) {
          return Promise.resolve({
            paused: false,
            seconds: 0,
            elapsedMs: 0,
            generation: 0,
            serverNowMs: now(),
            imported: false,
            canControl: true,
          });
        }
        return new Promise((resolve) => {
          resolveLateStatus = resolve;
        });
      },
      pause: async (gen) => ({
        paused: true,
        seconds: 10,
        elapsedMs: 10_000,
        generation: gen + 1,
        serverNowMs: now(),
        imported: true,
        canControl: true,
      }),
      resume: async (gen) => ({
        paused: false,
        seconds: 10,
        elapsedMs: 10_000,
        generation: gen + 1,
        serverNowMs: now(),
        imported: true,
        canControl: true,
      }),
      importSeconds: () =>
        new Promise((resolve) => {
          resolveImport = resolve;
        }),
    };

    const ctrl = createCompanyClockController(
      { hosted: true, owner: true, initialElapsed: 90, started: true },
      { now, transport, syncBus, timers: timers.api, hostEvents: host },
    );
    await flushMicrotasks();

    // Another tab already imported (gen 1) and paused (gen 2) before our importSeconds resolves
    syncBus.post({
      paused: true,
      elapsedMs: 90_000,
      generation: 2,
      imported: true,
      sentAtMs: clockMs,
    });
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Late import response (gen 1, paused=false) must NOT unpause or regress generation
    resolveImport({
      paused: false,
      seconds: 90,
      elapsedMs: 90_000,
      generation: 1,
      serverNowMs: clockMs,
      imported: true,
      canControl: true,
    });
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Stale and same-generation broadcasts must NOT unpause
    syncBus.post({ paused: false, elapsedMs: 95_000, generation: 1, imported: true, sentAtMs: clockMs });
    syncBus.post({ paused: false, elapsedMs: 95_000, generation: 2, imported: true, sentAtMs: clockMs });
    expect(ctrl.getState()).toMatchObject({ paused: true, seconds: 90 });

    // Pending status started before started=false must be ignored if it resolves late
    void ctrl.reconcile();
    ctrl.updateOptions({ hosted: true, owner: true, initialElapsed: 90, started: false });
    resolveLateStatus({
      paused: false,
      seconds: 99,
      elapsedMs: 99_000,
      generation: 3,
      serverNowMs: clockMs,
      imported: true,
      canControl: true,
    });
    await flushMicrotasks();
    expect(ctrl.getState()).toMatchObject({ ready: false, canControl: false });
    expect(timers.activeCount()).toBe(0);

    ctrl.dispose();
  });

  it("validates snapshots, broadcasts, and formats clock", () => {
    expect(
      parseControlSnapshot({
        paused: false,
        seconds: 12,
        elapsedMs: 12300,
        generation: 1,
        serverNowMs: 999,
        imported: true,
        canControl: true,
      }).seconds,
    ).toBe(12);
    expect(() => parseControlSnapshot({ paused: "no" })).toThrow();
    expect(parseBroadcastPayload({ paused: true })).toBeNull();
    expect(formatClock(3661)).toBe("01:01:01");
  });
});

describe("localized pause confirmation modal", () => {
  it("renders English by default and supports RU and pt-BR", () => {
    const closed = renderToStaticMarkup(
      <PauseDialog open={false} busy={false} error={null} onCancel={() => {}} onConfirm={() => {}} />,
    );
    expect(closed).toBe("");

    const en = renderToStaticMarkup(
      <PauseDialog open busy={false} error={null} onCancel={() => {}} onConfirm={() => {}} />,
    );
    expect(en).toContain('role="dialog"');
    expect(en).toContain('aria-modal="true"');
    expect(en).toContain("Pause all company work?");
    expect(en).toContain("Cancel");
    expect(en).toContain("Pause work");

    const ru = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <PauseDialog open busy error="conflict" onCancel={() => {}} onConfirm={() => {}} />
      </LocaleProvider>,
    );
    expect(ru).toContain("Приостановить работу всей компании?");
    expect(ru).toContain("Отмена");
    expect(ru).toContain("Остановка…");
    expect(ru).toContain('role="alert"');

    const pt = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <PauseDialog open busy={false} error="failed" onCancel={() => {}} onConfirm={() => {}} />
      </LocaleProvider>,
    );
    expect(pt).toContain("Pausar todo o trabalho da empresa?");
    expect(pt).toContain("Cancelar");
    expect(pt).toContain("Pausar trabalho");
    expect(pt).toContain('role="alert"');

    // Hook SSR snapshot with started=false renders inert unready state without side effects
    function Probe({ started }: { started?: boolean }) {
      const clock = useCompanyClock({ hosted: true, owner: true, initialElapsed: 0, started });
      return <span>{`${clock.ready}:${clock.seconds}:${clock.paused}`}</span>;
    }
    expect(renderToStaticMarkup(<Probe started={false} />)).toBe("<span>false:0:false</span>");
  });
});
