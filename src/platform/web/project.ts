import { api, apiWrite, ApiError, left, pollVisible, apiCode } from "./api";
import { currentLanguage, type Copy } from "./ui/locale";
import type { Session } from "@contract";

const said: Copy<{ lost: string; unsaved: string; plan: string; syncing: string; stale: string; conflict: string }> = {
  en: { lost: "The connection to the server is lost", unsaved: "The changes are not saved", plan: "The plan was not saved", syncing: "Wait for the sync to finish", stale: "Outdated changes were skipped. Check the state of the project.", conflict: "Someone else has updated this. Check the changes." },
  ru: { lost: "Связь с сервером прервана", unsaved: "Изменения не сохранены", plan: "Не удалось сохранить план", syncing: "Подождите завершения синхронизации", stale: "Пропущены устаревшие изменения. Проверьте состояние проекта.", conflict: "Данные обновлены другим участником. Проверьте изменения." },
  "pt-BR": { lost: "A conexão com o servidor foi perdida", unsaved: "As alterações não foram salvas", plan: "O plano não foi salvo", syncing: "Aguarde o fim da sincronização", stale: "Alterações desatualizadas foram ignoradas. Verifique o estado do projeto.", conflict: "Outra pessoa atualizou estes dados. Confira as alterações." },
};

const refused = (error: ApiError) => (apiCode(error) === "revision_conflict" ? said[currentLanguage()].conflict : error.message);

/** The keys of a project's documents (the records map is the host's composition table). */
type Key<R> = keyof R & string;

/**
 * What the platform client is told about the project it serves (the host passes it from its composition table;
 * the platform knows no slice): where the signed-in people are read, which record they change, which
 * records a participant (not the owner) may write, how a record is saved on its own, and which saves must survive a closing page.
 */
export type ProjectWiring<R> = {
  /** The project document endpoint (read whole or since a revision, written as a batch). */
  project: string;
  /** The endpoint that returns the session with its members. */
  people: string;
  /** The record that holds the crew; it is re-read when the members change. */
  crew: Key<R>;
  /** The records a participant may write (the owner writes all). */
  participantMay: readonly Key<R>[];
  /** The endpoint a single record is saved at. */
  state: (key: Key<R>, owner: boolean) => string;
  /** Whether saving this record must survive the page closing (`keepalive`). */
  keepalive: (key: Key<R>) => boolean;
};
type Snapshot<R> = {
  revision: number;
  credits: number;
  records: { [K in Key<R>]?: { revision: number; value: R[K] } };
};
/** A receipt names a record's `value` only when the server stored something else than was sent. */
type Saved = { revision: number; credits: number; value?: unknown };

// Each slice owns its endpoint. Mutations are serialised in this tab,
// and compared against the per-slice revision on the server. A competing
// edit can never be silently replaced by a stale whole-project snapshot.
export class ProjectClient<R extends Record<string, unknown>> {
  private data: Snapshot<R> = { revision: -1, credits: 0, records: {} };
  private queue = Promise.resolve();
  private writes = 0;
  /** The keys of the writes not sent yet, in their order. */
  private waiting: Key<R>[] = [];
  private polling = false;
  private generation = 0;
  private epoch = 0;
  private reloading = false;
  private stopped = false;
  private down = false;
  private readonly pending = new AbortController();
  private subscriber?: (changed: Set<Key<R>>, message?: string) => void;
  constructor(
    public session: Session,
    private expired: () => void,
    private readonly wiring: ProjectWiring<R>,
  ) {}
  get owner() {
    return !!this.session.user?.owner;
  }
  /** A write or the reread after a refused one is under way: what is stored is not yet what the screen shows. */
  get busy() {
    return this.writes > 0 || this.reloading;
  }
  get credits() {
    return this.data.credits;
  }
  /** What to say while the server does not answer; nothing once it answers again. */
  get lost() {
    return this.down ? said[currentLanguage()].lost : undefined;
  }
  private link(down: boolean) {
    if (down === this.down) return;
    this.down = down;
    this.subscriber?.(new Set());
  }
  read<K extends Key<R>>(key: K): R[K] | undefined {
    return this.data.records[key]?.value as R[K] | undefined;
  }
  async hydrate(signal?: AbortSignal) {
    this.data = await api<Snapshot<R>>(this.wiring.project, { signal });
  }
  /** A read's signal: it ends with the client, and with the tick of the poll that asked. */
  private until(tick?: AbortSignal) {
    return tick ? AbortSignal.any([this.pending.signal, tick]) : this.pending.signal;
  }
  private async poll(force = false, tick?: AbortSignal) {
    if (this.stopped || this.polling || this.writes || (!force && document.hidden)) return;
    this.polling = true;
    const generation = this.generation;
    try {
      const next = await api<Snapshot<R> | undefined>(this.wiring.project + "?since=" + this.data.revision, {
        signal: this.until(tick),
      });
      if (this.stopped || generation !== this.generation) return;
      this.link(false);
      const changed = new Set<Key<R>>();
      if (next) {
        for (const id of Object.keys(next.records) as Key<R>[]) {
          if (next.records[id]!.revision !== this.data.records[id]?.revision) changed.add(id);
        }
        this.data = next;
      }
      if (changed.size) this.subscriber?.(changed);
    } catch (error) {
      // A write or a session change started meanwhile: the request may have left with a cookie that is gone.
      if (generation === this.generation && !left(tick)) this.report(error);
    } finally {
      this.polling = false;
    }
  }
  private report(error: unknown) {
    if (this.stopped) return;
    if (error instanceof ApiError && error.status === 401) {
      this.pending.abort();
      this.stopped = true;
      this.expired();
    } else if (error instanceof ApiError) this.subscriber?.(new Set(), refused(error));
    else this.link(true);
  }
  /** Read the server now (after a server-side change such as an exclusion), not at the next poll. */
  async refresh() {
    await this.poll(true);
  }
  async refreshPeople(tick?: AbortSignal) {
    if (this.stopped || this.writes) return;
    const generation = this.generation;
    try {
      const next = await api<Session>(this.wiring.people, { signal: this.until(tick) });
      // As in poll: an answer overtaken by a write or a session change is dropped, a refusal included.
      if (this.stopped || generation !== this.generation) return;
      this.link(false);
      if (!next.user || next.user.id !== this.session.user?.id) {
        this.pending.abort();
        this.stopped = true;
        this.expired();
        return;
      }
      if (!this.stopped && JSON.stringify(next.members) !== JSON.stringify(this.session.members)) {
        this.session = next;
        this.subscriber?.(new Set([this.wiring.crew]));
      }
    } catch (error) {
      if (generation === this.generation && !left(tick)) this.report(error);
    }
  }
  /**
   * A change that replaces the session (a new name brings a new cookie). It takes its turn in the write queue: writes
   * made before it finish under the old session, writes made during it wait for the new one, and nothing is polled
   * meanwhile. A refusal is the caller's alone: queued writes go on and nobody is signed out by it.
   */
  changeSession(change: () => Promise<Session>): Promise<void> {
    this.generation++;
    this.writes++;
    const run = async () => {
      try {
        this.session = await change();
      } finally {
        this.writes--;
      }
    };
    const result = this.queue.then(run);
    this.queue = result.catch(() => undefined);
    return result;
  }
  listen(callback: (keys: Set<Key<R>>, message?: string) => void) {
    this.subscriber = callback;
    const stops = [pollVisible(1800, (tick) => this.poll(false, tick)), pollVisible(5000, (tick) => this.refreshPeople(tick))];
    return () => {
      this.subscriber = undefined;
      for (const stop of stops) stop();
    };
  }
  async idle() {
    let timer: number | undefined;
    const late = new Promise<false>((resolve) => {
      timer = window.setTimeout(() => resolve(false), 15000);
    });
    const drained = await Promise.race([this.queue.then(() => true as const), late]);
    clearTimeout(timer);
    // A write stuck in the 507 retry loop must not block sign-out, and must
    // never be replayed under another session afterwards.
    if (!drained) this.stop();
    await this.queue;
  }
  stop() {
    this.pending.abort();
    this.stopped = true;
  }
  /** `quiet` (only while not `busy`): nobody asked for this write, so a refusal of it is said to nobody; the screen still reads the state again. */
  put<K extends Key<R>>(key: K, value: R[K], quiet?: boolean) {
    return this.write({ [key]: value } as unknown as Partial<R>, false, undefined, quiet);
  }
  async initialize(records: Partial<R>) {
    let cause: unknown; // of this write alone: writes are queued, another one's refusal is not ours
    const saved = await this.write(records, true, (error) => (cause = error));
    if (!saved) throw Error(said[currentLanguage()].plan, { cause });
  }
  private write(values: Partial<R>, batch: boolean, failed?: (error: unknown) => void, quiet?: boolean) {
    const keys = Object.keys(values) as Key<R>[];
    if (this.reloading) {
      this.subscriber?.(new Set(keys), said[currentLanguage()].syncing);
      return Promise.resolve(false);
    }
    if (this.stopped || (!this.owner && (batch || keys.some((k) => !this.wiring.participantMay.includes(k)))))
      return Promise.resolve(false);
    const epoch = this.epoch;
    this.generation++;
    this.writes++;
    this.waiting.push(...keys);
    const send = async () => {
      this.waiting.splice(0, keys.length);
      try {
        if (this.stopped) return false;
        if (this.epoch !== epoch) {
          this.subscriber?.(new Set(keys), said[currentLanguage()].stale);
          return false;
        }
        const changes = Object.fromEntries(
          keys.map((key) => [key, { revision: this.data.records[key]?.revision ?? 0, value: values[key] }]),
        );
        let credits: number;
        const revisions: Partial<Record<Key<R>, number>> = {};
        let stored: Partial<R> = {};
        if (batch) {
          const receipt = await apiWrite<{
            credits: number;
            revisions: Partial<Record<Key<R>, number>>;
            values?: Partial<R>;
          }>(
            this.wiring.project,
            {
              method: "POST",
              body: JSON.stringify(changes),
              signal: this.pending.signal,
            },
          );
          credits = receipt.credits;
          Object.assign(revisions, receipt.revisions);
          stored = receipt.values ?? {};
        } else {
          const id = keys[0]!;
          if (JSON.stringify(this.data.records[id]?.value) === JSON.stringify(values[id])) return true;
          const res = await apiWrite<Saved>(this.wiring.state(id, this.owner), {
            method: "PUT",
            body: JSON.stringify(changes[id]),
            signal: this.pending.signal,
            keepalive: this.wiring.keepalive(id),
          });
          credits = res.credits;
          revisions[id] = res.revision;
          if (res.value !== undefined) stored = { [id]: res.value } as Partial<R>;
        }
        if (this.stopped) return false;
        const previous = this.data.credits;
        this.data.credits = credits;
        for (const key of keys)
          this.data.records = {
            ...this.data.records,
            [key]: { revision: revisions[key], value: stored[key] ?? values[key] },
          };
        // What the server stored differently is shown as it is, or the next write from the screen would take it back.
        // A write of the same record still waiting carries the screen as it is now and brings its own answer.
        const differs = new Set(keys.filter((key) => stored[key] !== undefined && !this.waiting.includes(key)));
        if (!this.stopped && (differs.size || previous !== credits)) this.subscriber?.(differs);
        return true;
      } catch (error) {
        // Never apply a queued stale payload against a newer revision.
        this.epoch++;
        this.reloading = true;
        failed?.(error);
        if (!quiet || (error instanceof ApiError && error.status === 401)) this.report(error);
        if (!this.stopped)
          try {
            const previous = this.data;
            await this.hydrate(this.pending.signal);
            const changed = new Set(keys);
            for (const id of Object.keys(this.data.records) as Key<R>[]) {
              if (this.data.records[id]?.revision !== previous.records[id]?.revision) changed.add(id);
            }
            const told = error instanceof ApiError ? refused(error) : said[currentLanguage()].unsaved;
            this.subscriber?.(changed, quiet ? undefined : told);
          } catch (e) {
            // The screen goes back to what the server last said; the failure has been told already.
            if (e instanceof ApiError && e.status === 401) this.report(e);
            // With the line down the refusal above said nothing of the write itself.
            else if (!this.stopped) this.subscriber?.(new Set(keys), quiet || error instanceof ApiError ? undefined : said[currentLanguage()].unsaved);
          } finally {
            this.reloading = false;
          }
        return false;
      } finally {
        this.writes--;
      }
    };
    const result = this.queue.then(send, send);
    this.queue = result.then(() => undefined);
    return result;
  }
}
