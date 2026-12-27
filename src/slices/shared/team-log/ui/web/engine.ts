import { api, ApiError } from "#api";
import {
  MAX_LINES,
  MAX_PARTICIPANTS,
  recipient,
  type MeetingAction,
  author,
  response,
  type Change,
  type Delivery,
  type Line,
  type Meeting,
  type Participant,
  type ResultEvent,
  type Runtime,
  type StopReason,
} from "./meeting";
import { request } from "./request";
import { copy } from "./copy";
import { randomId } from "#api";

export const MAX_LANES = 4;
export type Fault = "storage" | "conflict" | "limit" | "invalid" | "denied" | "changed";
export type Issue = "capacity" | "invalid" | "changed";
export type Snapshot = {
  meeting: Meeting;
  active: ReadonlySet<string>;
  fault?: Fault;
  issue?: Issue;
  loaded: boolean;
  unsaved: boolean;
};
export type Journal = {
  read: (scope: string) => Promise<Meeting>;
  write: (room: Meeting, event: Change) => Promise<Meeting>;
};
const endpoint = "/api/shared/team-log";
export const empty = (scope: string): Meeting => ({ scope, version: 0, members: [], lines: [] });
const journal: Journal = {
  async read(scope) {
    const { meetings } = await api<{ meetings: Meeting[] }>(endpoint, {
      signal: AbortSignal.timeout(12000),
    });
    return meetings.find((r) => r.scope === scope) ?? empty(scope);
  },
  write: ({ scope, version }, event) =>
    api<Meeting>(endpoint, {
      method: "POST",
      body: JSON.stringify({ scope, version, event }),
      signal: AbortSignal.timeout(12000),
      keepalive: event.type === "stop",
    }),
};
const mapFailure = (e: unknown): Fault => {
  if (e instanceof ApiError) {
    if ([401, 403].includes(e.status)) return "denied";
    if (e.status === 409) return "conflict";
    if (e.status === 422) return "invalid";
    if (e.status === 507) return "limit";
  }
  return "storage";
};
/** `kept`: a pause already stopped the meeting around this running call. */
type Job = { line: Line; person: Participant; controller: AbortController; started: boolean; kept?: boolean };
type Command = Extract<Change, { type: "send" | "follow" | "retry" }>;
type CommitResult = { ok: true; added: Line[] } | { ok: false };

function protectedLines(lines: readonly Line[]) {
  const parents = new Set(
    lines.filter((l) => l.status === "pending" && l.replyTo).map((l) => l.replyTo!),
  );
  let count = 0;
  for (const line of lines) {
    if (line.status === "pending" || parents.has(line.id)) count++;
  }
  return { count, parents };
}

export class MeetingEngine {
  private room: Meeting;
  private writes = Promise.resolve();
  private jobs = new Map<string, Job>();
  private fault?: Fault;
  private issue?: Issue;
  private unsaved: ResultEvent[] = [];
  /** A line whose write got no answer: sent again unchanged, it is the same line. */
  private unsure?: { body: string; request: string };
  // Answers that arrived while work was paused. They are written after the pause ends or on leaving, and
  // never trigger a second call.
  private held = new Map<string, ResultEvent>();
  private loaded = false;
  private closed = false;
  private epoch = 0;
  private reading = 0;
  constructor(
    scope: string,
    private current: () => Runtime,
    private render: (state: Snapshot) => void,
    private store: Journal = journal,
  ) {
    this.room = empty(scope);
  }
  private publish() {
    if (!this.closed)
      this.render({
        meeting: this.room,
        active: new Set(this.jobs.keys()),
        loaded: this.loaded,
        fault: this.fault,
        issue: this.issue,
        unsaved: this.unsaved.length > 0,
      });
  }
  private fail(issue: Issue) {
    this.issue = issue;
    this.publish();
    return false;
  }
  private cancelJobs() {
    this.epoch++;
    for (const job of this.jobs.values()) job.controller.abort();
    this.jobs.clear();
  }
  // A reload only reads the journal and retries unacknowledged writes. It
  // never dispatches a paid question, even if an old line is still pending.
  async load() {
    const read = ++this.reading;
    this.loaded = false;
    this.publish();
    try {
      await this.writes;
      const fresh = await this.store.read(this.room.scope);
      if (this.closed || read !== this.reading) return;
      this.room = fresh;
      this.fault = undefined;
      this.issue = undefined;
      while (this.unsaved.length) {
        const event = this.unsaved[0]!;
        if (this.awaited(event.id)) this.room = await this.store.write(this.room, event);
        this.unsaved.shift();
      }
      this.loaded = true;
    } catch (error) {
      this.fault = mapFailure(error);
      if (this.fault === "denied") {
        this.room = empty(this.room.scope);
        this.unsaved = [];
      }
    }
    this.publish();
  }
  private commit(event: Change): Promise<CommitResult> {
    const run = async (): Promise<CommitResult> => {
      if (this.fault) {
        if (this.fault !== "denied" && (event.type === "answer" || event.type === "fail")) {
          this.unsaved.push(event);
          this.publish();
        }
        return { ok: false };
      }
      try {
        const before = new Set(this.room.lines.map((l) => l.id));
        this.room = await this.store.write(this.room, event);
        const added = this.room.lines.filter((l) => !before.has(l.id));
        this.publish();
        return { ok: true, added };
      } catch (error) {
        this.fault = mapFailure(error);
        if (this.fault === "denied") {
          this.room = empty(this.room.scope);
          this.unsaved = [];
        } else if ((this.fault === "storage" || this.fault === "conflict") && (event.type === "answer" || event.type === "fail"))
          this.unsaved.push(event);
        this.cancelJobs();
        this.publish();
        return { ok: false };
      }
    };
    const done = this.writes.then(run);
    this.writes = done.then(() => {});
    return done;
  }
  observe() {
    const runtime = this.current();
    if (!runtime.paused && this.held.size && this.loaded && !this.fault) void this.release();
    if (!this.jobs.size) return;
    if (runtime.paused) {
      // Once per call: stop() publishes, and the render it causes observes again.
      if ([...this.jobs.values()].some((job) => !job.kept)) this.stop("paused");
    } else if (!(runtime.ask || runtime.deliver)) this.stop("changed");
    else
      // A participant who was excluded or reassigned stops only their own replies.
      for (const job of this.jobs.values())
        if (!runtime.roster.some((p) => p.id === job.person.id && p.identity === job.person.identity))
          this.drop(job);
  }
  private drop(job: Job) {
    job.controller.abort();
    this.jobs.delete(job.line.id);
    this.held.delete(job.line.id);
    this.pump();
    void this.commit({ type: "fail", id: job.line.id, cause: "unavailable" });
  }
  private async release() {
    const events = [...this.held.values()];
    this.held.clear();
    for (const event of events) {
      if (this.awaited(event.id)) await this.commit(event);
    }
  }
  /** Whether the line still takes an answer; one that came during a pause does too. */
  private awaited(id: string) {
    const status = this.room.lines.find((l) => l.id === id)?.status;
    return status === "pending" || status === "paused";
  }
  stop(cause: StopReason) {
    const live = this.jobs.size > 0 || this.room.lines.some((l) => l.status === "pending");
    if (cause === "paused") {
      // A call already running may still return its (paid) answer: keep it for the resume.
      for (const job of this.jobs.values())
        if (!job.started) {
          job.controller.abort();
          this.jobs.delete(job.line.id);
        } else job.kept = true;
    } else this.cancelJobs();
    this.publish();
    if (live && this.loaded && !this.fault) void this.commit({ type: "stop", cause });
  }
  dispose() {
    this.closed = true;
    if (this.jobs.size) this.stop("interrupted");
    else this.cancelJobs();
    void this.release();
  }
  // The host's guests seed an EMPTY meeting. In a meeting that already has members they are added only when the
  // host brings a message for them: the captain's own invitations and exclusions stand, nobody is removed and no
  // answer under way is cut. Entering again without a message therefore writes nothing at all.
  async initialize(ids: readonly string[], message?: string, messageId?: string) {
    if (!this.loaded || this.closed || this.fault) return false;
    this.issue = undefined;
    const key = messageId ? "message/" + messageId : undefined;
    if (key && this.room.applied?.includes(key)) return true;
    const valid = [...new Set(ids)];
    if (valid.some((id) => !this.current().roster.some((p) => p.id === id && p.route)))
      return this.fail("invalid");
    const present = this.room.members.map((m) => m.id);
    const trimmed = message?.trim();
    const members = present.length && !trimmed ? present : [...new Set([...present, ...valid])];
    if (members.length > MAX_PARTICIPANTS) return this.fail("capacity");
    if (key && trimmed) {
      if (!valid.length || trimmed.length > 1600) return this.fail("invalid");
      if (protectedLines(this.room.lines).count + 1 + valid.length > MAX_LINES) return this.fail("capacity");
    }
    if (members.length > present.length && !(await this.participants(members, trimmed ? undefined : key)))
      return false;
    if (!key || !trimmed) return true;
    return this.send({ type: "send", mode: "chat", text: trimmed, to: valid, request: key });
  }
  async action(action: MeetingAction) {
    if (!action.id || !action.agentIds.length || this.closed || this.fault || !this.loaded) return false;
    this.issue = undefined;
    const key = "action/" + action.id;
    if (this.room.applied?.includes(key)) return true;
    const ids = [...new Set(action.agentIds)];
    const present = this.room.members.map((m) => m.id);
    if (action.type === "invite") {
      if (ids.some((id) => !this.current().roster.some((p) => p.id === id && p.route)))
        return this.fail("invalid");
      const next = [...new Set([...present, ...ids])];
      if (next.length > MAX_PARTICIPANTS) return this.fail("capacity");
      return this.participants(next, key);
    }
    if (action.type === "exclude") {
      if (ids.some((id) => !present.includes(id))) return this.fail("invalid");
      return this.participants(
        present.filter((id) => !ids.includes(id)),
        key,
      );
    }
    if (action.type !== "summary" || ids.length !== 1 || !present.includes(ids[0]!) || this.jobs.size)
      return this.fail("invalid");
    return this.send({
      type: "send",
      mode: "summary",
      text: copy[this.current().language].summaryRequest,
      to: ids,
      request: key,
    });
  }
  async participants(ids: readonly string[], request?: string) {
    if (!this.loaded || this.closed || this.fault || this.current().paused) return false;
    this.issue = undefined;
    const unique = [...new Set(ids)];
    if (unique.length > MAX_PARTICIPANTS) return this.fail("capacity");
    const roster = this.current().roster;
    const members = await Promise.all(
      unique.map(async (id) => {
        const p = roster.find((p) => p.id === id);
        const saved = this.room.members.find((m) => m.id === id);
        if (p?.route) return author(p);
        if (saved) return saved;
        throw Error("disconnected");
      }),
    ).catch(() => undefined);
    if (!members) return this.fail("invalid");
    if (this.closed || this.current().paused) return false;
    const gone = this.room.members.filter(
      (m) => !members.some((n) => n.id === m.id && n.fingerprint === m.fingerprint),
    );
    if (gone.length) {
      this.cancelJobs();
      this.forgetHeld(gone);
    }
    const committed = await this.commit({ type: "members", members, request });
    return committed.ok;
  }
  // An answer kept for the end of a pause belongs to its author: once the author is out, it is never written.
  private forgetHeld(gone: readonly Meeting["members"][number][]) {
    for (const id of Array.from(this.held.keys())) {
      const author = this.room.lines.find((l) => l.id === id)?.author;
      if (author && gone.some((m) => m.id === author.id && m.fingerprint === author.fingerprint))
        this.held.delete(id);
    }
  }
  async send(event: Command) {
    const runtime = this.current();
    if (this.closed || this.fault || !this.loaded || runtime.paused || !(runtime.ask || runtime.deliver))
      return false;
    this.issue = undefined;
    // The paid answer is already here: write it instead of asking again.
    if (event.type === "retry" && this.held.has(event.id)) {
      await this.release();
      return true;
    }
    if (
      event.type === "send" &&
      (!event.to.length ||
        (event.mode === "summary" && event.to.length !== 1) ||
        new Set(event.to).size !== event.to.length)
    )
      return this.fail("invalid");
    if (event.type === "send" && !event.request) {
      const body = JSON.stringify(event);
      if (this.unsure?.body !== body) this.unsure = { body, request: "line/" + randomId() };
      else if (this.room.applied?.includes(this.unsure.request)) {
        this.unsure = undefined;
        return true;
      }
      event = { ...event, request: this.unsure.request };
    }
    const generation = this.epoch;
    const previous = event.type === "retry" ? this.room.lines.find((l) => l.id === event.id) : undefined;
    if (event.type === "retry" && !previous) return this.fail("invalid");
    const ids =
      event.type === "send" ? event.to : event.type === "follow" ? [event.to] : [previous!.author.id];
    const targets: Participant[] = [];
    for (const id of ids) {
      const candidate = runtime.roster.find((p) => p.id === id && p.route);
      const saved = previous?.author ?? this.room.members.find((m) => m.id === id);
      if (!saved) return this.fail("invalid");
      if (!candidate || (await author(candidate)).fingerprint !== saved.fingerprint)
        return this.fail("changed");
      targets.push(candidate);
    }
    if (this.closed || this.epoch !== generation || this.current().paused) return false;
    if (event.type === "send" || event.type === "follow") {
      const { count, parents } = protectedLines(this.room.lines);
      const added =
        event.type === "send" ? 1 + event.to.length : 1 + (parents.has(event.parent) ? 0 : 1);
      if (count + added > MAX_LINES) return this.fail("capacity");
    }
    const committed = await this.commit(event);
    if (!committed.ok) return false;
    if (event.type === "send") this.unsure = undefined;
    if (this.closed || this.epoch !== generation || this.current().paused) {
      this.stop("interrupted");
      return true;
    }
    const lines =
      event.type === "retry"
        ? this.room.lines.filter((l) => l.status === "pending" && l.id === previous?.id)
        : committed.added.filter((l) => l.status === "pending");
    for (const line of lines) {
      const person = targets.find((p) => p.id === line.author.id);
      const running = this.jobs.get(line.id);
      // A retried line is pending again: the next pause has to stop it.
      if (running) running.kept = false;
      else if (person)
        this.jobs.set(line.id, { line, person, controller: new AbortController(), started: false });
    }
    this.observe();
    this.pump();
    return true;
  }
  private pump() {
    this.publish();
    if (this.closed || this.fault) return;
    // The inbox owns delivery. Limit simultaneous local calls and never
    // overlap requests to the same machine/profile when using the direct port.
    const lanes = new Set([...this.jobs.values()].filter((j) => j.started).map((j) => j.person.route));
    for (const job of this.jobs.values()) {
      if (lanes.size >= MAX_LANES) break;
      if (job.started || lanes.has(job.person.route)) continue;
      job.started = true;
      lanes.add(job.person.route);
      void this.invoke(job).finally(() => {
        if (this.jobs.get(job.line.id) === job) {
          this.jobs.delete(job.line.id);
          this.pump();
        }
      });
    }
  }
  private async invoke({ line, person, controller }: Job) {
    const { signal } = controller;
    const runtime = this.current();
    const stillHere = () =>
      !signal.aborted &&
      !this.closed &&
      this.current().roster.some((m) => m.id === person.id && m.identity === person.identity);
    if (!stillHere() || runtime.paused) {
      this.observe();
      return;
    }
    let event: ResultEvent;
    try {
      const current = this.room.lines.find((item) => item.id === line.id);
      if (!current || current.status !== "pending") return;
      const {entry,history,senderId,publicText,participants,mode} = request(this.room, current);
      const delivery: Delivery = {
        id: line.id,
        recipientId: person.id,
        entry,
        history,
        signal,
        senderId,
        scope: this.room.scope,
        participants, publicText, mode,
      };
      const answer = runtime.deliver
        ? await runtime.deliver(delivery)
        : await runtime.ask!(person.id, entry, history, signal);
      event = response(line.id, typeof answer === "string" ? answer : answer.text);
      const target = recipient(this.room, line, answer);
      if (
        event.type === "answer" &&
        target &&
        this.current().roster.some((m) => m.id === target && m.route)
      )
        event.recipientId = target;
    } catch (error) {
      if (signal.aborted) return;
      if (
        (error instanceof Error && (error.name === "AbortError" || error.name === "TimeoutError")) ||
        (error instanceof ApiError && [401, 403, 409, 502, 503].includes(error.status))
      ) {
        // The pause already marked this reply; otherwise only this reply is lost, others go on.
        if (this.current().paused) return;
        await this.commit({ type: "fail", id: line.id, cause: "unavailable" });
        return;
      }
      event = { type: "fail", id: line.id, cause: "unavailable" };
    }
    if (!stillHere()) {
      this.observe();
      return;
    }
    if (this.current().paused) {
      this.held.set(line.id, event);
      return;
    }
    const committed = await this.commit(event);
    if (!committed.ok || !stillHere()) return;
    // The journal admits at most one structured hop. Loading a journal
    // never enqueues a pending message on its own.
    const next = committed.added.find(
      (l) => l.automatic && l.replyTo === line.id && l.status === "pending",
    );
    if (!next || this.jobs.has(next.id)) return;
    const peer = this.current().roster.find((p) => p.id === next.author.id && p.route);
    const fingerprint = peer
      ? await author(peer)
          .then((a) => a.fingerprint)
          .catch(() => "")
      : "";
    if (!stillHere()) return;
    if (!peer || fingerprint !== next.author.fingerprint) {
      void this.commit({ type: "fail", id: next.id, cause: "unavailable" });
      return;
    }
    if (!this.jobs.has(next.id)) {
      this.jobs.set(next.id, {
        line: next,
        person: peer,
        controller: new AbortController(),
        started: false,
      });
    }
  }
}

