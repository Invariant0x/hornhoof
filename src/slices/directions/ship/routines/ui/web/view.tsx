import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CrewInitiative, LifeEvent, LifeItem, LifeProps } from "@contract";
import type { LifePersonWithProfile as LifePerson, LifeSnapshotWithProfiles as LifeSnapshot } from "../../contract/life";
import { api, ApiError } from "#api";
import { Badge, Button, Notice } from "#controls";
import { useLocale } from "#locale";
import { createFeed, type FeedState } from "./feed";
import { eventText, furnitureName, motiveText, roomName, say, shipClock, word, type Names } from "./labels";
import { BiographySection, ProgressSection } from "./profile";
import styles from "./routines.module.css";

type Language = ReturnType<typeof useLocale>["language"];
type Actions = {
  owner: boolean;
  initiative: (enabled: boolean) => void;
  hold: (id: string, hold: boolean) => void;
  revert: (id: string) => void;
  muster: (rooms: number[]) => void;
  clear: () => void;
};

function namesFor(life: LifeSnapshot, language: Language, directory?: LifeProps["directory"]): Names {
  const people = new Map(life.people.map((p) => [p.id, p.name]));
  for (const m of directory?.members ?? []) people.set(m.id, m.name);
  const items = new Map(life.items.map((i) => [i.id, i]));
  return {
    person: (id) => people.get(id) ?? id,
    item: (id) => {
      const item = items.get(id);
      return item ? word(language, "kind", item.kind) : id;
    },
    surface: (id) => {
      const s = life.surfaces.find((x) => x.id === id);
      return s ? `${word(language, "surface", s.kind)} · ${roomName(language, s.room)}` : id;
    },
  };
}

function Dots({ value, label }: { value: number; label: string }) {
  return (
    <span className={styles.dots} role="img" aria-label={`${label}: ${value}/5`}>
      {[1, 2, 3, 4, 5].map((n) => (
        <i key={n} data-on={n <= value} />
      ))}
    </span>
  );
}

function Meter({ value, label }: { value: number; label: string }) {
  const percent = Math.round(Math.max(0, Math.min(100, value)));
  return (
    <div className={styles.meter}>
      <span>{label}</span>
      <div role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
        <b style={{ width: `${percent}%` }} data-low={percent < 25} />
      </div>
    </div>
  );
}

function whereIs(language: Language, life: LifeSnapshot, item: LifeItem, names: Names) {
  if ("person" in item.at) return say(language, "carriedBy", { name: names.person(item.at.person) });
  const surface = life.surfaces.find((s) => s.id === (item.at as { surface: string }).surface);
  return surface ? say(language, "at", { place: names.surface(surface.id) }) : "";
}

/** Character block of one member (crew card). */
export function Character({ person, language, names, compact = false }: { person?: LifePerson; language: Language; names: Names; compact?: boolean }) {
  if (!person) return <p className={styles.muted}>{say(language, "noPerson")}</p>;
  const t = person.traits;
  if (compact)
    return (
      <p className={styles.line} aria-label={say(language, "character")}>
        {(["patience", "tidiness", "sociability"] as const).map((k) => (
          <span key={k}>
            {say(language, `trait.${k}`)} <Dots value={t[k]} label={say(language, `trait.${k}`)} />
          </span>
        ))}
        <span>{word(language, "chrono", t.chronotype)}</span>
        <span>{word(language, "drink", t.drink)}</span>
        <span>{t.habits.map((h) => word(language, "habit", h)).join(", ")}</span>
      </p>
    );
  return (
    <>
      <section className={styles.character} aria-label={say(language, "character")}>
        <h3>{say(language, "character")}</h3>
        <dl>
          {(["patience", "tidiness", "sociability"] as const).map((k) => (
            <div key={k}>
              <dt>{say(language, `trait.${k}`)}</dt>
              <dd>
                <Dots value={t[k]} label={say(language, `trait.${k}`)} />
              </dd>
            </div>
          ))}
          <div>
            <dt>{say(language, "chronotype")}</dt>
            <dd>{word(language, "chrono", t.chronotype)}</dd>
          </div>
          <div>
            <dt>{say(language, "drink")}</dt>
            <dd>{word(language, "drink", t.drink)}</dd>
          </div>
          <div>
            <dt>{say(language, "habits")}</dt>
            <dd>{t.habits.map((h) => word(language, "habit", h)).join(", ")}</dd>
          </div>
          <div>
            <dt>{say(language, "now")}</dt>
            <dd>
              {word(language, "activity", person.activity)} — {motiveText(language, person.motive)}
            </dd>
          </div>
          <div>
            <dt>{say(language, "holding")}</dt>
            <dd>{person.holding ? names.item(person.holding) : say(language, "nothing")}</dd>
          </div>
        </dl>
      </section>
      <BiographySection bio={person.biography} language={language} names={names} />
      <ProgressSection progress={person.progress} language={language} names={names} />
    </>
  );
}

function People({ life, language, names, actions }: { life: LifeSnapshot; language: Language; names: Names; actions: Actions }) {
  if (!life.people.length) return <p className={styles.muted}>{say(language, "empty")}</p>;
  return (
    <ul className={styles.people}>
      {life.people.map((p) => (
        <li key={p.id}>
          <div className={styles.head}>
            <strong>{p.name}</strong>
            {p.progress && <Badge>{say(language, "levelShort", { n: p.progress.level })}</Badge>}
            <Badge>{roomName(language, p.room)}</Badge>
            {actions.owner && (
              <Button variant="ghost" onClick={() => actions.hold(p.id, p.activity !== "hold")}>
                {say(language, p.activity === "hold" ? "release" : "hold")}
              </Button>
            )}
          </div>
          <p>
            {word(language, "activity", p.activity)}
            {p.step ? ` · ${word(language, "step", p.step.kind)}` : ""} — {motiveText(language, p.motive)}
          </p>
          <p className={styles.muted}>
            {say(language, "holding")}: {p.holding ? names.item(p.holding) : say(language, "nothing")}
          </p>
          {(p.progress || p.biography?.motivation) && (
            <p className={styles.meta}>
              {p.progress ? `${p.progress.xp} XP · ${say(language, "acceptedTasks", { n: p.progress.acceptedTasks })}` : ""}
              {p.progress && p.biography?.motivation ? " · " : ""}
              {p.biography?.motivation ? word(language, "motivation", p.biography.motivation) : ""}
            </p>
          )}
          <Character person={p} language={language} names={names} compact />
          {p.relations && p.relations.length > 0 && (
            <p className={styles.line} aria-label={say(language, "relations")}>
              {p.relations.map((r) => (
                <span key={r.with} data-tone={r.affinity >= 0 ? "warm" : "cold"}>
                  {names.person(r.with)} {r.affinity > 0 ? "+" : ""}
                  {r.affinity}
                  {r.helped > 0 ? ` · ${r.helped}×` : ""}
                </span>
              ))}
            </p>
          )}
          <div className={styles.needs}>
            {(["energy", "nourishment", "social", "comfort"] as const).map((k) => (
              <Meter key={k} value={p.needs[k]} label={say(language, `need.${k}`)} />
            ))}
          </div>
        </li>
      ))}
    </ul>
  );
}

/** The order makes sense only if there is another built room, not under alarm, to gather in. */
function canLeave(life: LifeSnapshot, room: number): boolean {
  const built = new Set(life.surfaces.map((s) => s.room));
  return [...built].some((r) => r !== room && !life.alarm?.rooms.includes(r));
}

/** The server answers one Russian phrase; the panel says it in the reader's language, by action and status. */
export function actionErrorText(error: unknown, path: string, language: Language): string {
  const status = error instanceof ApiError ? error.status : 0;
  if (status === 403) return say(language, "captainOnly");
  if (status === 422 && path === "/muster") return say(language, "musterNowhere");
  // The server's 409 is either "the game is paused" or, for the all-clear, "there is no alarm".
  if (status === 409 && error instanceof Error && error.message.includes("пауз")) return say(language, "shipPaused");
  if (status === 409 && path === "/muster/clear") return say(language, "noAlarm");
  return say(language, "actionFailed");
}

function Items({ life, language, names, actions }: { life: LifeSnapshot; language: Language; names: Names; actions: Actions }) {
  const rooms = useMemo(() => {
    const byRoom = new Map<number, LifeItem[]>();
    for (const item of life.items) {
      const surface = life.surfaces.find((s) => s.id === item.home);
      const room = surface?.room ?? Number(item.id.split("-")[1]);
      byRoom.set(room, [...(byRoom.get(room) ?? []), item]);
    }
    return [...byRoom.entries()].sort((a, b) => a[0] - b[0]);
  }, [life.items, life.surfaces]);
  return (
    <div className={styles.rooms}>
      {rooms.map(([room, items]) => (
        <section key={room} aria-label={roomName(language, room)}>
          <h4>
            {roomName(language, room)}
            {actions.owner && !life.alarm?.rooms.includes(room) && canLeave(life, room) && (
              <Button variant="ghost" onClick={() => actions.muster([room])}>
                {say(language, "musterRoom", { room: roomName(language, room) })}
              </Button>
            )}
          </h4>
          <ul>
            {items.map((item) => (
              <li key={item.id} data-state={item.state}>
                <span className={styles.itemName}>{word(language, "kind", item.kind)}</span>
                <span className={styles.itemState} data-tone={item.state}>
                  {word(language, "state", item.state)}
                </span>
                <span className={`${styles.muted} ${styles.itemWhere}`}>
                  {item.owner ? say(language, "ownedBy", { name: names.person(item.owner) }) : say(language, "shared")} · {whereIs(language, life, item, names)}
                </span>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}

function Goods({ life, language }: { life: LifeSnapshot; language: Language }) {
  const g = life.goods;
  return (
    <dl className={styles.goods}>
      {(["tea", "cocoa", "rations", "reserve"] as const).map((k) => (
        <div key={k}>
          <dt>{say(language, `goods.${k}`)}</dt>
          <dd data-low={g[k] === 0}>{g[k]}</dd>
        </div>
      ))}
      <div>
        <dt>{say(language, "goods.order")}</dt>
        <dd>
          <Meter value={g.order} label={say(language, "goods.order")} />
        </dd>
      </div>
    </dl>
  );
}

function Journal({ events, language, names }: { events: LifeEvent[]; language: Language; names: Names }) {
  if (!events.length) return <p className={styles.muted}>{say(language, "noEvents")}</p>;
  return (
    <ol className={styles.journal}>
      {[...events]
        .reverse()
        .slice(0, 30)
        .map((e, n) => (
          <li key={`${e.at}-${n}`}>
            <time>{shipClock(e.at)}</time> {eventText(language, e, names)}
          </li>
        ))}
    </ol>
  );
}

function Initiatives({ list, language, names, actions }: { list: CrewInitiative[]; language: Language; names: Names; actions: Actions }) {
  if (!list.length) return <p className={styles.muted}>{say(language, "noInitiatives")}</p>;
  return (
    <ul className={styles.initiatives}>
      {[...list].reverse().map((i) => (
        <li key={i.id}>
          <span>
            {furnitureName(language, i.code)} · {say(language, "by", { name: names.person(i.by) })} ·{" "}
            {i.reason === "route" ? say(language, "gain", { n: Math.round(i.gain) }) : say(language, "gainSocial")}
          </span>
          {i.state === "done" && actions.owner ? (
            <Button variant="danger" onClick={() => actions.revert(i.id)}>
              {say(language, "revert")}
            </Button>
          ) : (
            <Badge>{say(language, i.state === "done" ? "done" : "reverted")}</Badge>
          )}
        </li>
      ))}
    </ul>
  );
}

/** What goes last into the agent's work instructions, exactly as the server compiles it. */
export function AgentBlock({ text, language }: { text?: string; language: Language }) {
  if (!text) return null;
  return (
    <section className={styles.agentBlock} aria-label={say(language, "agentBlock")}>
      <h4>{say(language, "agentBlock")}</h4>
      <pre>{text}</pre>
    </section>
  );
}

export function LifePanel({
  life,
  language,
  directory,
  actions,
  clockSeconds,
  error,
  retry,
}: {
  life?: LifeSnapshot;
  language: Language;
  directory?: LifeProps["directory"];
  actions: Actions;
  clockSeconds?: number;
  error?: string;
  retry?: () => void;
}) {
  const notice = error ? (
    <>
      <Notice error>{error}</Notice>
      {retry && <Button onClick={retry}>{say(language, "retry")}</Button>}
    </>
  ) : null;
  if (!life) return <div className={styles.panel}>{notice ?? <p className={styles.muted}>{say(language, "loading")}</p>}</div>;
  const names = namesFor(life, language, directory);
  const social = life.social ? names.surface(life.social.surface) : say(language, "noSocial");
  return (
    <div className={styles.panel}>
      <header>
        <h2>{say(language, "title")}</h2>
        <Badge>
          {say(language, "clock")} {shipClock(clockSeconds ?? life.seconds)}
        </Badge>
        {life.paused && <Badge>{say(language, "paused")}</Badge>}
      </header>
      {notice}
      {life.alarm && (
        <div className={styles.alarm} role="alert">
          <strong>{say(language, "alarm", { rooms: life.alarm.rooms.map((r) => roomName(language, r)).join(", ") })}</strong>
          {life.alarm.safe !== undefined && <span> · {say(language, "alarmSafe", { room: roomName(language, life.alarm.safe) })}</span>}
          {actions.owner && (
            <Button variant="danger" onClick={actions.clear}>
              {say(language, "allClear")}
            </Button>
          )}
        </div>
      )}
      {actions.owner && (
        <label className={styles.switch}>
          <input type="checkbox" checked={life.initiative} onChange={(e) => actions.initiative(e.target.checked)} />
          {say(language, "initiativeSwitch")}
        </label>
      )}
      <section aria-label={say(language, "people")}>
        <h3>{say(language, "people")}</h3>
        <People life={life} language={language} names={names} actions={actions} />
      </section>
      <section aria-label={say(language, "items")}>
        <h3>{say(language, "items")}</h3>
        <Items life={life} language={language} names={names} actions={actions} />
      </section>
      <section aria-label={say(language, "goods")}>
        <h3>{say(language, "goods")}</h3>
        <Goods life={life} language={language} />
        <p>
          {say(language, "social")}: {social}
        </p>
      </section>
      <section aria-label={say(language, "journal")}>
        <h3>{say(language, "journal")}</h3>
        <Journal events={life.events} language={language} names={names} />
      </section>
      <section aria-label={say(language, "initiatives")}>
        <h3>{say(language, "initiatives")}</h3>
        <Initiatives list={life.initiatives} language={language} names={names} actions={actions} />
      </section>
    </div>
  );
}

export default function View(props: LifeProps) {
  const { language } = useLocale();
  const { endpoint, life: given, onChange, owner = false, memberId, directory } = props;
  const [feed, setFeed] = useState<FeedState>({});
  const [actionError, setActionError] = useState<string>();
  const handle = useRef<ReturnType<typeof createFeed> | undefined>(undefined);
  const [tick, setTick] = useState(0);

  useEffect(() => {
    if (given || !endpoint) return;
    const f = createFeed(endpoint, (path) => api<LifeSnapshot | undefined>(path), setFeed);
    handle.current = f;
    void f.poll();
    const timer = setInterval(() => void f.poll(), 1500);
    return () => {
      clearInterval(timer);
      f.stop();
      handle.current = undefined;
    };
  }, [endpoint, given === undefined]);

  const [adopted, setAdopted] = useState<LifeSnapshot>();
  const life = given && adopted && adopted.revision > given.revision ? adopted : (given ?? feed.snapshot);
  const [block, setBlock] = useState<string>();
  useEffect(() => {
    if (!memberId || !endpoint) return;
    let alive = true;
    api<{ text?: string }>(`${endpoint}/character/${encodeURIComponent(memberId)}?lang=${encodeURIComponent(language)}`)
      .then((r) => alive && setBlock(r?.text))
      .catch(() => alive && setBlock(undefined));
    return () => {
      alive = false;
    };
  }, [memberId, endpoint, language, life?.revision]);
  const anchor = useRef({ at: Date.now(), seconds: 0 });
  useEffect(() => {
    anchor.current = { at: Date.now(), seconds: life?.seconds ?? 0 };
    setTick(0);
  }, [life?.revision, life?.seconds]);
  useEffect(() => {
    if (!life || life.paused) return;
    const timer = setInterval(() => setTick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [life?.paused, life === undefined]);
  const clockSeconds = life ? anchor.current.seconds + (life.paused || !tick ? 0 : (Date.now() - anchor.current.at) / 1000) : undefined;

  const post = useCallback(
    async (path: string, body: object) => {
      if (!endpoint) return;
      try {
        const next = await api<LifeSnapshot>(`${endpoint}${path}`, { method: "POST", body: JSON.stringify(body) });
        setActionError(undefined);
        setAdopted(next);
        handle.current?.adopt(next);
        onChange?.(next);
      } catch (error) {
        setActionError(actionErrorText(error, path, language));
      }
    },
    [endpoint, onChange, language],
  );
  const actions: Actions = {
    owner,
    initiative: (enabled) => void post("/initiative", { enabled }),
    hold: (id, hold) => void post("/hold", { id, hold }),
    revert: (id) => void post("/revert", { id }),
    muster: (rooms) => void post("/muster", { rooms }),
    clear: () => void post("/muster/clear", {}),
  };
  const error = actionError ?? (given ? undefined : feed.error);
  const retry = () => {
    setActionError(undefined);
    void handle.current?.poll();
  };

  if (memberId) {
    const names = life ? namesFor(life, language, directory) : { person: (id: string) => id, item: (id: string) => id, surface: (id: string) => id };
    return (
      <div className={styles.card}>
        {error && <Notice error>{error}</Notice>}
        <Character person={life?.people.find((p) => p.id === memberId)} language={language} names={names} />
        <AgentBlock text={block} language={language} />
      </div>
    );
  }
  return <LifePanel life={life} language={language} directory={directory} actions={actions} clockSeconds={clockSeconds} error={error} retry={retry} />;
}
