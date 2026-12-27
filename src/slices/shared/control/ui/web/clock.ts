import { api, ApiError, bounded } from "#api";

const CONTROL_ENDPOINT = "/api/shared/control";
const SYNC_CHANNEL_NAME = "hornhoof.control.v1";

const POLL_INTERVAL_MS = 5_000;
/** No request of the clock waits longer: after it the outcome is unknown. */
const REQUEST_TIMEOUT_MS = 15_000;
const FOCUS_DEDUPE_MS = 300;

export type ControlSnapshot = {
  paused: boolean;
  elapsedMs: number;
  generation: number;
  canControl: boolean;
};

export type BroadcastPayload = {
  paused: boolean;
  elapsedMs: number;
  generation: number;
};

export type CompanyClockOptions = {
  hosted: boolean;
  owner: boolean;
  initialElapsed: number;
  started?: boolean;
};

export type ClockUpdate = Pick<CompanyClockOptions, "owner" | "started">;

type NormalizedOptions = {
  hosted: boolean;
  owner: boolean;
  initialElapsed: number;
  started: boolean;
};

/** Why the last pause or resume did not go through. */
export type ClockError = "conflict" | "storage" | "server" | "refused" | "connection" | null;

export type ClockViewState = {
  paused: boolean;
  seconds: number;
  ready: boolean;
  canControl: boolean;
  confirmOpen: boolean;
  busy: boolean;
  error: ClockError;
  /** The connection was lost and the state could not be read either: the request may have reached the server. */
  outcomeUnknown: boolean;
};

export type ControlTransport = {
  status: (signal?: AbortSignal) => Promise<ControlSnapshot>;
  pause: (generation: number) => Promise<ControlSnapshot>;
  resume: (generation: number) => Promise<ControlSnapshot>;
};

export type SyncBus = {
  post: (payload: BroadcastPayload) => void;
  subscribe: (handler: (payload: BroadcastPayload) => void) => () => void;
  close?: () => void;
};

export type ClockTimer = {
  setTimeout: (fn: () => void, ms: number) => unknown;
  clearTimeout: (handle: unknown) => void;
  setInterval: (fn: () => void, ms: number) => unknown;
  clearInterval: (handle: unknown) => void;
};

export type HostEvents = {
  isHidden: () => boolean;
  subscribe: (onFocusOrVisible: () => void) => () => void;
};

export type ControllerDeps = {
  now?: () => number;
  transport?: ControlTransport;
  syncBus?: SyncBus;
  timers?: ClockTimer;
  hostEvents?: HostEvents;
  autoStart?: boolean;
};

function isFiniteNonNegative(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

function normalizeSeconds(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  return Math.floor(value);
}

/** The server answered, but not with a state of the clock. */
class BadAnswer extends Error {
  constructor() {
    super("Invalid control response");
  }
}

function causeOf(failure: unknown): Exclude<ClockError, null> {
  if (failure instanceof BadAnswer) return "server";
  if (!(failure instanceof ApiError)) return "connection";
  if (failure.status === 507) return "storage";
  if (failure.status === 409) return "conflict";
  // A success without a body is an error of the server as well.
  return failure.status >= 500 || failure.status < 300 ? "server" : "refused";
}

export function parseControlSnapshot(raw: unknown): ControlSnapshot {
  if (!raw || typeof raw !== "object") {
    throw new BadAnswer();
  }
  const obj = raw as Record<string, unknown>;
  if (
    typeof obj.paused !== "boolean" ||
    !isFiniteNonNegative(obj.elapsedMs) ||
    !isFiniteNonNegative(obj.generation) ||
    typeof obj.canControl !== "boolean"
  ) {
    throw new BadAnswer();
  }
  return {
    paused: obj.paused,
    elapsedMs: Math.floor(obj.elapsedMs),
    generation: Math.floor(obj.generation),
    canControl: obj.canControl,
  };
}

export function parseBroadcastPayload(raw: unknown): BroadcastPayload | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  if (
    typeof obj.paused !== "boolean" ||
    !isFiniteNonNegative(obj.elapsedMs) ||
    !isFiniteNonNegative(obj.generation)
  ) {
    return null;
  }
  return {
    paused: obj.paused,
    elapsedMs: Math.floor(obj.elapsedMs),
    generation: Math.floor(obj.generation),
  };
}

function createApiTransport(): ControlTransport {
  const send = async (path: string, init: RequestInit) =>
    parseControlSnapshot(await api<unknown>(`${CONTROL_ENDPOINT}${path}`, { ...init, signal: bounded(init.signal ?? undefined, REQUEST_TIMEOUT_MS) }));
  return {
    status: (signal) => send("", { method: "GET", signal }),
    pause: (generation) => send("/pause", { method: "POST", body: JSON.stringify({ generation }) }),
    resume: (generation) => send("/resume", { method: "POST", body: JSON.stringify({ generation }) }),
  };
}

/** Tells the other tabs of this browser at once; without the channel they learn it from their own poll. */
function createBrowserSyncBus(): SyncBus {
  const listeners = new Set<(payload: BroadcastPayload) => void>();
  let channel: BroadcastChannel | null = null;

  if (typeof BroadcastChannel !== "undefined") {
    try {
      channel = new BroadcastChannel(SYNC_CHANNEL_NAME);
      channel.addEventListener("message", (event: MessageEvent) => {
        const parsed = parseBroadcastPayload(event.data);
        if (!parsed) return;
        for (const listener of listeners) {
          listener(parsed);
        }
      });
    } catch {
      channel = null;
    }
  }

  return {
    post(payload: BroadcastPayload) {
      try {
        channel?.postMessage(payload);
      } catch {
        /* Channel may be closed during teardown. */
      }
    },
    subscribe(handler) {
      listeners.add(handler);
      return () => {
        listeners.delete(handler);
      };
    },
    close() {
      listeners.clear();
      try {
        channel?.close();
      } catch {
        /* Ignore close errors. */
      }
      channel = null;
    },
  };
}

function createBrowserHostEvents(): HostEvents {
  return {
    isHidden() {
      return typeof document !== "undefined" && document.visibilityState === "hidden";
    },
    subscribe(onFocusOrVisible) {
      if (typeof window === "undefined" || typeof document === "undefined") {
        return () => {};
      }
      const onVisibility = () => {
        // Switching away never pauses; returning never unpauses, only reconciles.
        if (document.visibilityState === "visible") {
          onFocusOrVisible();
        }
      };
      const onFocus = () => onFocusOrVisible();
      const onOnline = () => onFocusOrVisible();
      document.addEventListener("visibilitychange", onVisibility);
      window.addEventListener("focus", onFocus);
      window.addEventListener("online", onOnline);
      return () => {
        document.removeEventListener("visibilitychange", onVisibility);
        window.removeEventListener("focus", onFocus);
        window.removeEventListener("online", onOnline);
      };
    },
  };
}

const defaultTimers: ClockTimer = {
  setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout: (handle) => globalThis.clearTimeout(handle as ReturnType<typeof setTimeout>),
  setInterval: (fn, ms) => globalThis.setInterval(fn, ms),
  clearInterval: (handle) => globalThis.clearInterval(handle as ReturnType<typeof setInterval>),
};

export type CompanyClockController = {
  getState: () => ClockViewState;
  subscribe: (listener: () => void) => () => void;
  start: () => void;
  updateOptions: (options: ClockUpdate) => void;
  request: (pause: boolean) => void;
  confirmPause: () => Promise<void>;
  cancelPause: () => void;
  reconcile: () => Promise<void>;
  dispose: () => void;
};

export function createCompanyClockController(
  initialOptions: CompanyClockOptions,
  deps: ControllerDeps = {},
): CompanyClockController {
  const now = deps.now ?? (() => Date.now());
  const transport = deps.transport ?? createApiTransport();
  const timers = deps.timers ?? defaultTimers;
  const hostEvents = deps.hostEvents ?? createBrowserHostEvents();
  const externalSyncBus = deps.syncBus;

  let options: NormalizedOptions = {
    hosted: initialOptions.hosted,
    owner: initialOptions.owner,
    initialElapsed: normalizeSeconds(initialOptions.initialElapsed),
    started: initialOptions.started !== false,
  };

  let active = false;
  let runtimeAttached = false;
  let paused = false;
  let baseElapsedMs = options.initialElapsed * 1000;
  let anchorWallMs = now();
  let generation = 0;
  let serverCanControl = options.started && !options.hosted;
  let ready = options.started && !options.hosted;
  let confirmOpen = false;
  let busy = false;
  let error: ClockError = null;
  let outcomeUnknown = false;

  let sessionSeq = 0;
  let mutationSeq = 0;
  let lastReconcileAttemptMs = -Infinity;
  let inflightGet: AbortController | null = null;
  let tickTimer: unknown = null;
  let pollTimer: unknown = null;
  let activeSyncBus: SyncBus | null = null;
  let unsubscribeSync: (() => void) | null = null;
  let unsubscribeHost: (() => void) | null = null;

  const listeners = new Set<() => void>();

  function isRunning(): boolean {
    return active && options.started;
  }

  function currentElapsedMs(atMs: number): number {
    if (!options.started || paused || (options.hosted && !ready)) return baseElapsedMs;
    return baseElapsedMs + Math.max(0, atMs - anchorWallMs);
  }

  function computeViewState(): ClockViewState {
    const canControl = options.started && options.owner && (options.hosted ? serverCanControl : true);
    return {
      paused,
      seconds: Math.floor(currentElapsedMs(now()) / 1000),
      ready,
      canControl,
      confirmOpen,
      busy,
      error,
      outcomeUnknown,
    };
  }

  let cachedState: ClockViewState = computeViewState();

  function emit() {
    const next = computeViewState();
    if (
      next.paused === cachedState.paused &&
      next.seconds === cachedState.seconds &&
      next.ready === cachedState.ready &&
      next.canControl === cachedState.canControl &&
      next.confirmOpen === cachedState.confirmOpen &&
      next.busy === cachedState.busy &&
      next.error === cachedState.error &&
      next.outcomeUnknown === cachedState.outcomeUnknown
    ) {
      return;
    }
    cachedState = next;
    for (const listener of listeners) {
      listener();
    }
  }

  function clearTick() {
    if (tickTimer !== null) {
      timers.clearTimeout(tickTimer);
      tickTimer = null;
    }
  }

  function scheduleTick() {
    clearTick();
    if (!isRunning() || paused || (options.hosted && !ready)) return;
    const elapsed = currentElapsedMs(now());
    const delay = Math.max(16, 1000 - (elapsed % 1000));
    tickTimer = timers.setTimeout(() => {
      tickTimer = null;
      if (!isRunning() || paused || (options.hosted && !ready)) return;
      emit();
      scheduleTick();
    }, delay);
  }

  function clearPoll() {
    if (pollTimer !== null) {
      timers.clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function startPoll() {
    clearPoll();
    if (!isRunning() || !options.hosted) return;
    pollTimer = timers.setInterval(() => {
      // A read on its way is waited for: a new one each tick would cancel every slow answer.
      if (!isRunning() || !options.hosted || hostEvents.isHidden() || inflightGet) return;
      void fetchStatus(false);
    }, POLL_INTERVAL_MS);
  }

  function abortInflightGet() {
    if (inflightGet) {
      inflightGet.abort();
      inflightGet = null;
    }
  }

  function broadcastCurrent() {
    if (!isRunning()) return;
    activeSyncBus?.post({
      paused,
      elapsedMs: currentElapsedMs(now()),
      generation,
    });
  }

  /** A window that asks for what is already so (another tab, a poll) closes. */
  function dropSettledWindow() {
    if (busy || (confirmOpen ? !paused : paused)) return;
    confirmOpen = false;
    error = null;
  }

  /** A read asked after `asked` was shown may be behind it: a pause the disk did not take is gone after a restart. */
  function applyRead(snapshot: ControlSnapshot, asked: number) {
    if (generation === asked) ready = false;
    applyAuthoritativeSnapshot(snapshot);
  }

  function applyAuthoritativeSnapshot(snapshot: ControlSnapshot): boolean {
    if (ready && snapshot.generation < generation) {
      return false;
    }
    paused = snapshot.paused;
    baseElapsedMs = snapshot.elapsedMs;
    anchorWallMs = now();
    generation = snapshot.generation;
    serverCanControl = snapshot.canControl;
    ready = true;
    outcomeUnknown = false;
    dropSettledWindow();
    scheduleTick();
    emit();
    return true;
  }

  async function fetchStatus(force: boolean): Promise<void> {
    if (!isRunning() || !options.hosted) return;
    const ts = now();
    if (!force && ts - lastReconcileAttemptMs < FOCUS_DEDUPE_MS) {
      emit();
      return;
    }
    lastReconcileAttemptMs = ts;

    abortInflightGet();
    const ctrl = new AbortController();
    inflightGet = ctrl;
    const seqAtStart = mutationSeq;
    const session = sessionSeq;
    const asked = generation;

    try {
      const snap = await transport.status(ctrl.signal);
      if (!isRunning() || session !== sessionSeq || ctrl.signal.aborted || seqAtStart !== mutationSeq) {
        return;
      }
      applyRead(snap, asked);
    } catch {
      /* Transient read failure keeps last known state until next reconciliation. */
    } finally {
      if (inflightGet === ctrl) {
        inflightGet = null;
      }
    }
  }

  function handleBroadcast(payload: BroadcastPayload) {
    if (!isRunning()) return;
    if (options.hosted && !ready) {
      void fetchStatus(true);
      return;
    }
    if (payload.generation <= generation) return;
    paused = payload.paused;
    baseElapsedMs = payload.elapsedMs;
    anchorWallMs = now();
    generation = payload.generation;
    ready = true;
    dropSettledWindow();
    scheduleTick();
    emit();
  }

  function handleFocusOrVisible() {
    if (!isRunning()) return;
    // Tab visibility/focus must NEVER unpause; only refresh wall-clock display and reconcile.
    emit();
    scheduleTick();
    if (options.hosted) {
      void fetchStatus(false);
    }
  }

  async function runResume(): Promise<void> {
    if (!isRunning() || busy || !paused || !options.owner) return;
    if (!options.hosted) {
      paused = false;
      anchorWallMs = now();
      generation += 1;
      error = null;
      scheduleTick();
      emit();
      broadcastCurrent();
      return;
    }
    if (!ready || !serverCanControl) return;
    await change(false);
  }

  /** Asks the server to pause or to resume. The reason of the last failure stays until this one is answered. */
  async function change(wantPause: boolean): Promise<void> {
    const session = sessionSeq;
    const targetGeneration = generation;
    mutationSeq += 1;
    abortInflightGet();
    busy = true;
    emit();
    try {
      const snap = await (wantPause ? transport.pause(targetGeneration) : transport.resume(targetGeneration));
      if (!isRunning() || session !== sessionSeq) return;
      mutationSeq += 1;
      busy = false;
      confirmOpen = false;
      error = null;
      if (applyAuthoritativeSnapshot(snap)) {
        broadcastCurrent();
      } else {
        emit();
      }
    } catch (err: unknown) {
      if (!isRunning() || session !== sessionSeq) return;
      await explainFailure(wantPause, causeOf(err), session);
    }
  }

  /** After any failure the screen shows the server's state: the request may have arrived and its answer not. */
  async function explainFailure(wantPause: boolean, cause: ClockError, session: number): Promise<void> {
    mutationSeq += 1;
    abortInflightGet();
    const asked = generation;
    let read = false;
    try {
      // A read of its own: a poll or a focus cancels the shared one, and this answer is waited for. It is bounded,
      // as the window's buttons are off until it ends.
      const snap = await transport.status(AbortSignal.timeout(POLL_INTERVAL_MS));
      if (!isRunning() || session !== sessionSeq) return;
      applyRead(snap, asked);
      read = true;
    } catch {
      if (!isRunning() || session !== sessionSeq) return;
    }
    busy = false;
    if (paused === wantPause) {
      confirmOpen = false;
      error = null;
      broadcastCurrent();
    } else {
      error = cause;
      outcomeUnknown = cause === "connection" && !read;
    }
    emit();
  }

  async function confirmPause(): Promise<void> {
    if (!isRunning() || busy || !confirmOpen) return;
    if (!options.owner) {
      confirmOpen = false;
      error = null;
      emit();
      return;
    }
    if (!options.hosted) {
      baseElapsedMs = currentElapsedMs(now());
      paused = true;
      generation += 1;
      confirmOpen = false;
      error = null;
      clearTick();
      emit();
      broadcastCurrent();
      return;
    }
    if (!ready || !serverCanControl) return;
    await change(true);
  }

  function cancelPause() {
    if (!isRunning() || busy || (!confirmOpen && !error)) return;
    confirmOpen = false;
    error = null;
    emit();
  }

  function request(wantPause: boolean) {
    if (!isRunning() || busy) return;
    const canControl = options.owner && (options.hosted ? ready && serverCanControl : ready);
    if (!canControl) return;
    if (wantPause) {
      if (paused) return;
      // Clicking stop only opens confirmation; work continues until explicitly confirmed.
      confirmOpen = true;
      error = null;
      emit();
    } else {
      if (!paused) return;
      void runResume();
    }
  }

  function attachRuntime() {
    if (runtimeAttached || !isRunning()) return;
    runtimeAttached = true;
    activeSyncBus = externalSyncBus ?? createBrowserSyncBus();
    unsubscribeSync = activeSyncBus.subscribe(handleBroadcast);
    unsubscribeHost = hostEvents.subscribe(handleFocusOrVisible);
    if (options.hosted) {
      startPoll();
      void fetchStatus(true);
    } else {
      scheduleTick();
    }
  }

  function detachRuntime() {
    sessionSeq += 1;
    clearTick();
    clearPoll();
    abortInflightGet();
    if (!runtimeAttached) return;
    runtimeAttached = false;
    unsubscribeSync?.();
    unsubscribeSync = null;
    unsubscribeHost?.();
    unsubscribeHost = null;
    if (!externalSyncBus) {
      activeSyncBus?.close?.();
    }
    activeSyncBus = null;
  }

  /** `hosted` and `initialElapsed` are fixed for the life of a clock: only the owner and the start change. */
  function updateOptions(next: ClockUpdate) {
    const nextStarted = next.started !== false;
    const startedChanged = nextStarted !== options.started;
    if (!startedChanged && next.owner === options.owner) return;

    if (startedChanged && !nextStarted && !options.hosted && !paused && ready) {
      baseElapsedMs = currentElapsedMs(now());
    }
    options = { ...options, owner: next.owner, started: nextStarted };

    if (!options.started) {
      if (startedChanged) {
        detachRuntime();
        ready = false;
        serverCanControl = false;
        confirmOpen = false;
        busy = false;
        error = null;
      }
      emit();
      return;
    }

    if (startedChanged) {
      confirmOpen = false;
      busy = false;
      error = null;
      lastReconcileAttemptMs = -Infinity;
      if (options.hosted) {
        ready = false;
        serverCanControl = false;
        paused = false;
        generation = 0;
        baseElapsedMs = options.initialElapsed * 1000;
        anchorWallMs = now();
      } else {
        ready = true;
        serverCanControl = true;
        if (!paused) anchorWallMs = now();
      }
      if (active) {
        attachRuntime();
      }
      emit();
      return;
    }

    if (!options.owner && !busy) {
      confirmOpen = false;
      error = null;
    }
    if (active) {
      scheduleTick();
    }
    emit();
  }

  function start() {
    if (active) return;
    active = true;
    if (options.started) {
      attachRuntime();
    }
  }

  function dispose() {
    if (!active) return;
    active = false;
    busy = false;
    detachRuntime();
  }

  if (deps.autoStart !== false) {
    start();
  }

  return {
    getState: () => cachedState,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    start,
    updateOptions,
    request,
    confirmPause,
    cancelPause,
    reconcile: () => fetchStatus(true),
    dispose,
  };
}

export function formatClock(seconds: number): string {
  const safe = normalizeSeconds(seconds);
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(hours)}:${pad(minutes)}:${pad(secs)}`;
}
