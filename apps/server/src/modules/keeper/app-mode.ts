import type { FastifyRequest } from 'fastify';
import { loggable, modeRefusal, type ModeRefusal } from '../../errors.js';
import { FRESH_MS, freshState, type KeeperState, type Mode, type OffReason } from './state.js';

const CHECK_EVERY_MS = 1000;
/* How long the app waits, once it left lead for read with its keeper on the way back, for lead to come back before what
   may wait goes: a keeper that takes its next term at once is back well within it. */
export const REJOIN_MS = 10_000;

type Hook = { enter: () => unknown; leave: () => unknown };
/* One stay in lead: the hooks it entered, which are the only ones it leaves, and whether it has ended. */
type LeadStay = { entered: Hook[]; over: boolean };
/* The app left lead for read a moment ago: until when it waits for lead to come back, and who waits with it. */
type WayBack = { timer: NodeJS.Timeout; waiting: ((back: boolean) => void)[] };
type AppModeOptions = {
  dir: string;
  fromKeeper: boolean;
  everyMs?: number;
  staleMs?: number;
  now?: () => number;
  rejoinMs?: number;
  log: (line: string) => void;
};

/* The mode the app runs in: lead, read, maintenance or off. The keeper says it in keeper.json; an app with no keeper
   (tests, a compose file of an older build) leads. Work only a leader does registers with whenLead. */
export class AppMode {
  private mode: Mode = 'off';
  /* Why the keeper keeps the app off on purpose, by its last word while that is fresh; null with any other word. */
  private offReason: OffReason | null = null;
  private readonly hooks: Hook[] = [];
  private readonly atLeaving: (() => unknown)[] = [];
  private readonly atGone: (() => unknown)[] = [];
  private wayBack: WayBack | null = null;
  private readonly atChange: ((from: Mode, to: Mode) => unknown)[] = [];
  private stay: LeadStay = { entered: [], over: true };
  private timer: NodeJS.Timeout | null = null;
  private stopped = false;
  /* When the keeper gave its last fresh word. */
  private heardAt: number | null = null;
  /* Hook runs, one after another, so a quick lead, read, lead never overlaps its own work. */
  private pending: Promise<void> = Promise.resolve();

  constructor(private readonly opts: AppModeOptions) {}

  current(): Mode {
    return this.mode;
  }

  /* Why the app is off on purpose, while it is; null while it is not off, or is off only until it comes out of it. */
  offWhy(): OffReason | null {
    return this.mode === 'off' ? this.offReason : null;
  }

  start(): void {
    if (this.timer || this.stopped) return;
    if (!this.opts.fromKeeper) return this.change('lead');
    void this.check();
    this.timer = setInterval(() => void this.check(), this.opts.everyMs ?? CHECK_EVERY_MS);
    this.timer.unref();
  }

  /* Resolves when the work of the start or of any change so far has ended. */
  settled(): Promise<void> {
    return this.pending;
  }

  async stop(): Promise<void> {
    this.stopped = true;
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.change('off');
    await this.pending;
  }

  async check(): Promise<void> {
    if (this.stopped) return;
    const now = (this.opts.now ?? Date.now)();
    const word = this.opts.fromKeeper ? freshState(this.opts.dir, now, this.opts.staleMs) : null;
    if (word) this.heard(word);
    else {
      /* Off on purpose only while the keeper says so: one that stopped speaking may be gone, and a check should see it. */
      this.offReason = null;
      if (this.keeperWentSilent(now)) this.change('read');
    }
    await this.pending;
  }

  private heard(word: KeeperState): void {
    this.heardAt = Date.parse(word.at);
    this.offReason = word.mode === 'off' ? (word.off ?? null) : null;
    this.change(word.mode, word.rejoin === true);
  }

  /* A keeper that stopped speaking renews no lease either, so the database refuses this app's changes within the same
     ten seconds: the app says so itself and serves what it can read. Any other mode stays until the keeper's next word. */
  private keeperWentSilent(now: number): boolean {
    return this.opts.fromKeeper && this.mode === 'lead' && this.heardAt !== null && now - this.heardAt > (this.opts.staleMs ?? FRESH_MS);
  }

  /* Entered after whatever is pending, so a hook never starts ahead of or beside the ones registered before it. */
  whenLead(enter: () => unknown, leave: () => unknown): void {
    const hook = { enter, leave };
    this.hooks.push(hook);
    if (this.mode === 'lead') this.enterAfterPending(this.stay, [hook]);
  }

  /* For what follows every change of mode, whichever: each hook hears the mode before and the mode now, in the order they
     were registered and ahead of the work of lead mode. One that throws costs one log line. */
  onChange(hook: (from: Mode, to: Mode) => unknown): void {
    this.atChange.push(hook);
  }

  /* For what must not wait behind a slow hook: it runs in the very call that leaves lead, however that stay in lead went. */
  whenLeaving(now: () => unknown): void {
    this.atLeaving.push(now);
  }

  /* For what may wait out a short way back to lead, as the open sockets: it runs once the app left lead for read with
     its keeper on the way back and is not back within rejoinMs, and at once when it left lead any other way, or its
     keeper no longer says it is on the way back, or the app turns to maintenance or off on its way back. */
  whenGone(work: () => unknown): void {
    this.atGone.push(work);
  }

  /* Whether the app leads. Just after it left lead for read with its keeper on the way back it waits, for what is left
     of rejoinMs, for lead to come back, so work that came meanwhile is done then and not lost. */
  async leads(): Promise<boolean> {
    if (this.mode === 'lead') return true;
    const way = this.wayBack;
    if (!way) return false;
    return new Promise<boolean>(done => way.waiting.push(done));
  }

  /* rejoin: with read, the keeper said no other machine can lead before this one takes its next term. Only then do the
     sockets and the work that came meanwhile wait for lead: a keeper that goes silent, or hands the server over, or
     stops saying it, has them go at once, so nothing acts here while another machine may lead. */
  private change(next: Mode, rejoin = false): void {
    const was = this.mode;
    if (was === next) {
      if (this.wayBack && !rejoin) this.gone();
      return;
    }
    this.mode = next;
    this.opts.log(`Hornhoof now runs in ${next} mode.`);
    for (const hook of this.atChange) this.pending = this.pending.then(() => this.attempt('change', () => hook(was, next)));
    this.moved(was, next, rejoin);
  }

  /* What the move from one mode to another starts and ends: a stay in lead, or the way back after it. */
  private moved(was: Mode, next: Mode, rejoin: boolean): void {
    if (next === 'lead') {
      this.endWayBack(true);
      this.beginStay();
    } else if (was === 'lead') this.leftLead(next, rejoin);
    else if (this.wayBack) this.gone();
  }

  /* Lead is over: the app waits for it on the way back only for read with its keeper's word that it rejoins. */
  private leftLead(next: Mode, rejoin: boolean): void {
    this.endStay();
    if (next === 'read' && rejoin) this.beginWayBack();
    else this.gone();
  }

  private beginWayBack(): void {
    const timer = setTimeout(() => this.gone(), this.opts.rejoinMs ?? REJOIN_MS);
    timer.unref();
    this.wayBack = { timer, waiting: [] };
  }

  /* back: lead came back in time. Whoever waited hears which. */
  private endWayBack(back: boolean): void {
    const way = this.wayBack;
    if (!way) return;
    this.wayBack = null;
    clearTimeout(way.timer);
    for (const done of way.waiting) done(back);
  }

  private gone(): void {
    this.endWayBack(false);
    for (const work of this.atGone) void this.attempt('gone', work);
  }

  private beginStay(): void {
    this.stay = { entered: [], over: false };
    this.enterAfterPending(this.stay, [...this.hooks]);
  }

  private endStay(): void {
    const stay = this.stay;
    stay.over = true;
    for (const now of this.atLeaving) void this.attempt('leaving', now);
    this.pending = this.pending.then(() => this.leave(stay));
  }

  private enterAfterPending(stay: LeadStay, hooks: Hook[]): void {
    this.pending = this.pending.then(() => this.enter(stay, hooks));
  }

  /* A hook counts as entered from the moment it starts, since what it began needs its leave even if it then throws. */
  private async enter(stay: LeadStay, hooks: Hook[]): Promise<void> {
    for (const hook of hooks) {
      if (stay.over) return;
      stay.entered.push(hook);
      await this.attempt('enter', hook.enter);
    }
  }

  private async leave(stay: LeadStay): Promise<void> {
    for (const hook of stay.entered) await this.attempt('leave', hook.leave);
  }

  /* A hook that throws costs one log line and stops neither the others nor the change. */
  private async attempt(which: 'enter' | 'leave' | 'leaving' | 'gone' | 'change', work: () => unknown): Promise<void> {
    try {
      await work();
    } catch (err) {
      const what = which === 'change' ? 'A hook of a change of mode failed' : `A hook of lead mode failed on ${which}`;
      this.opts.log(`${what}: ${String(loggable(err).message)}`);
    }
  }
}

type AgentAccess = { close(): Promise<void> };
type AgentSqlHolder<A> = { agentSql?: A | null; agentSqlPending?: boolean };

/* How soon the database tool for agents is opened again while the machine leads and it did not open: after 5 s, then
   each time twice as long, at most once a minute (#2417). */
export const AGENT_SQL_RETRY = { firstMs: 5_000, mostMs: 60_000 } as const;
const GAVE_NONE = 'the database gave no role for it';
/* The line of a series names no address, as the database's: loggable hides only the password in one. */
const ADDRESS = /\b[a-z][a-z0-9+.-]*:\/\/\S+/gi;
const withoutAddress = (reason: string): string => reason.replace(ADDRESS, 'an address');
/* A socket's own error, as ECONNREFUSED, ENOTFOUND or ENOENT, names the database's host and port, its socket's path or its
   host's name: it is said by its code alone. The database's own words name no address of it (Security #2417). */
const SOCKET_CODE = /^E[A-Z]+$/;
function reasonOf(err: unknown): string {
  const { code } = Object(err) as { code?: unknown };
  if (typeof code === 'string' && SOCKET_CODE.test(code)) return `the database could not be reached (${code})`;
  return withoutAddress(String(loggable(err).message));
}

/* Opens the database tool for agents, one open at a time: the change of mode and the retry alike wait for the one on its
   way. The pools of the time before are closed once the open ended. */
class AgentSqlOpener<A extends AgentAccess> {
  private opening: Promise<void> | null = null;
  /* The series of tries while the machine leads and the tool did not open: its timer, and how long it waits next. */
  private series: { timer: NodeJS.Timeout | null; waitMs: number } | null = null;

  constructor(private readonly mode: AppMode, private readonly holder: AgentSqlHolder<A>, private readonly open: () => Promise<A | null>, private readonly log: (line: string) => void) {}

  once(): Promise<void> {
    return (this.opening ??= this.replace().finally(() => {
      this.opening = null;
    }));
  }

  /* Out of off the roles get their rights anew, as the copy may have been made anew meanwhile: an open still on its way
     from before the off is waited out, not shared. */
  async anew(): Promise<void> {
    await this.opening?.catch(() => undefined);
    return this.once();
  }

  /* An open that fails leaves the tool shut, as one that gives none does: the pools of the time before go either way. */
  private async replace(): Promise<void> {
    const before = this.holder.agentSql;
    try {
      this.holder.agentSql = await this.keptOutOfOff(await this.open());
    } catch (err) {
      this.holder.agentSql = null;
      throw err;
    } finally {
      this.holder.agentSqlPending = false;
      await before?.close().catch(() => undefined);
    }
  }

  /* An open that comes back while the app is off is closed at once: the way out of off opens anew anyway, and a try still
     on its way when the app stops would else keep its pools, and the orchestrator's login, open after the app closed its
     own (Security #2417). */
  private async keptOutOfOff(opened: A | null): Promise<A | null> {
    if (!opened || this.mode.current() !== 'off') return opened;
    await opened.close().catch(() => undefined);
    return null;
  }

  /* A failed open while the machine leads: one line says why, and tries follow on the clock until one opens it or the
     machine leaves lead. */
  failedInLead(why: string): void {
    if (this.series || this.mode.current() !== 'lead') return;
    this.log(`The database tool for agents did not open: ${why}. It is tried again while this machine leads, after ${AGENT_SQL_RETRY.firstMs / 1000} s and then twice as long each time, at most once a minute.`);
    this.series = { timer: null, waitMs: AGENT_SQL_RETRY.firstMs };
    this.next(this.series);
  }

  stop(): void {
    if (this.series?.timer) clearTimeout(this.series.timer);
    this.series = null;
  }

  private next(series: { timer: NodeJS.Timeout | null; waitMs: number }): void {
    series.timer = setTimeout(() => void this.tryAgain(series), series.waitMs);
    series.timer.unref();
  }

  private async tryAgain(series: { timer: NodeJS.Timeout | null; waitMs: number }): Promise<void> {
    series.timer = null;
    if (this.series !== series) return;
    if (this.wanted()) await this.once().catch(() => undefined);
    /* Stopped while the try was on its way: the machine left lead, and nothing more is tried. */
    if (this.series !== series) return;
    if (!this.wanted()) return this.stop();
    series.waitMs = Math.min(series.waitMs * 2, AGENT_SQL_RETRY.mostMs);
    this.next(series);
  }

  /* Whether the tool is still to be opened: the machine leads, and it is not open. */
  private wanted(): boolean {
    return this.mode.current() === 'lead' && !this.holder.agentSql;
  }
}

/* Where a keeper runs, the agents' database roles get their rights each time the app comes out of off, not when its
   process starts: a machine that keeps a copy starts on an empty database, and its tables and their rights come later,
   and again each time the copy is made anew. Until the first time, holder.agentSqlPending says the roles are on their
   way. A grant that gave none, or failed, as one of a start that came up in maintenance may, is tried again each time the
   app enters lead, and while it leads on the clock (#2417), so the database tool comes back without a restart. */
export function agentSqlFollowsMode<A extends AgentAccess>(opts: { mode: AppMode; holder: AgentSqlHolder<A>; open: () => Promise<A | null>; log: (line: string) => void }): void {
  const { mode, holder } = opts;
  const opener = new AgentSqlOpener(mode, holder, opts.open, opts.log);
  holder.agentSql = null;
  holder.agentSqlPending = true;
  mode.whenLeaving(() => opener.stop());
  mode.onChange(async (from, to) => {
    if (to === 'off') return;
    if (from !== 'off' && !(to === 'lead' && !holder.agentSql)) return;
    try {
      await (from === 'off' ? opener.anew() : opener.once());
    } catch (err) {
      /* Out of lead a failed open says so as any failed hook does; in lead the tries that follow say it once. Either line
         names no address of the database. */
      const why = reasonOf(err);
      if (mode.current() !== 'lead') throw new Error(why);
      return opener.failedInLead(why);
    }
    if (!holder.agentSql) opener.failedInLead(GAVE_NONE);
  });
}

type Asked = Pick<FastifyRequest, 'method' | 'url' | 'headers'>;
const READS = new Set(['GET', 'HEAD', 'OPTIONS']);
const pathOf = (url: string): string => url.split('?')[0]!;
const wantsSocket = (req: Asked): boolean => String(req.headers.upgrade ?? '').toLowerCase() === 'websocket';

/* What a machine that only reads still takes: a sign-in and a sign-out, which write nothing there, the CEO's answer
   to the question of which copy to go on from, which goes to the keeper, and the agents' tool calls, of which the
   ones that read are answered. */
const READ_POSTS = new Set(['/api/auth/login', '/api/auth/logout', '/api/network/question/go-on', '/api/network/question/wait', '/mcp']);

/* Why this mode turns the request away, or null when it lets it through. */
export function refusalOf(mode: Mode, req: Asked): ModeRefusal | null {
  if (mode === 'lead') return null;
  if (mode === 'off') return req.method === 'GET' && pathOf(req.url) === '/api/health' ? null : 'starting';
  if (mode === 'read' && req.method === 'POST' && READ_POSTS.has(pathOf(req.url))) return null;
  return READS.has(req.method) && !wantsSocket(req) ? null : mode === 'read' ? 'read_only' : 'maintenance';
}

export function modeGate(mode: AppMode): (req: FastifyRequest) => Promise<void> {
  return async req => {
    const refusal = refusalOf(mode.current(), req);
    if (refusal) throw modeRefusal(refusal);
  };
}

/* Work that runs only while leading, judged when the call runs: a call queued in lead that comes up after the app left
   it does nothing, unless lead comes back within a short way back, and then it is done. */
export function whileLeading<A extends unknown[]>(mode: AppMode, work: (...args: A) => Promise<void>): (...args: A) => Promise<void> {
  return async (...args) => {
    if (await mode.leads()) await work(...args);
  };
}
