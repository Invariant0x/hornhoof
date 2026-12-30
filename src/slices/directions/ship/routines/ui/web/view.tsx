import { useCallback, useEffect, useRef, useState } from "react";
import type { LifeProps } from "@contract";
import { api, ApiError } from "#api";
import { Badge, Button, Notice } from "#controls";
import { useLocale } from "#locale";
import type { WorldEvent, WorldPerson, WorldSnapshot } from "../../contract/world";
import { createFeed, type FeedState } from "./feed";
import { eventText, roomName, say, shipClock, word, type Names } from "./labels";
import { BiographySection, ProgressSection } from "./profile";
import styles from "./routines.module.css";

type Language = ReturnType<typeof useLocale>["language"];
type MemberProfile = Pick<WorldPerson,"id"|"traits"|"progress"|"biography">;
type Props = LifeProps & { aboard?: boolean; life?: WorldSnapshot; onChange?: (next: WorldSnapshot) => void };
type Actions = {
  owner: boolean;
  alive: (enabled: boolean) => void;
  hold: (id: string, hold: boolean) => void;
  revert: (id: number) => void;
  muster: (rooms: number[]) => void;
  clear: () => void;
};

function namesFor(world: WorldSnapshot | undefined, language: Language, directory?: LifeProps["directory"]): Names {
  const people = new Map(world?.people.map((p) => [p.id, p.name]));
  for (const m of directory?.members ?? []) people.set(m.id, m.name);
  const things = new Map(world?.things.map((t) => [t.id, t]));
  return {
    person: (id) => people.get(id) ?? id,
    thing: (id) => {
      const thing = things.get(id);
      if (!thing) return id;
      const kind = word(language, "kind", thing.kind);
      return thing.state ? `${kind} (${word(language, "state", thing.state)})` : kind;
    },
  };
}

type Shown = { language: Language; names: Names };

function Dots({ value, label }: { value: number; label: string }) {
  return (
    <span className={styles.dots} role="img" aria-label={`${label}: ${value}/5`}>
      {[1, 2, 3, 4, 5].map((n) => (
        <i key={n} data-on={n <= value} />
      ))}
    </span>
  );
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function Character({ person, language }: { person: MemberProfile; language: Language }) {
  const t = person.traits;
  return (
    <section className={styles.character} aria-label={say(language, "character")}>
      <h3>{say(language, "character")}</h3>
      <dl>
        {(["patience", "tidiness", "sociability"] as const).map((k) => (
          <Row key={k} label={say(language, `trait.${k}`)}>
            <Dots value={t[k]} label={say(language, `trait.${k}`)} />
          </Row>
        ))}
        <Row label={say(language, "chronotype")}>{word(language, "chrono", t.chronotype)}</Row>
        <Row label={say(language, "drink")}>{word(language, "drink", t.drink)}</Row>
        <Row label={say(language, "habits")}>{t.habits.map((h) => word(language, "habit", h)).join(", ")}</Row>
      </dl>
    </section>
  );
}

/** What they do and how, in their own words, and what the world knows of it. */
function Doing({ person, language, names }: { person: WorldPerson } & Shown) {
  const own = [person.doing, person.manner].filter(Boolean).join(" · ");
  const pose = person.step ? word(language, "step", person.step.kind) : word(language, "pose", person.pose);
  return (
    <dl className={styles.doing}>
      {own && <Row label={say(language, "now")}>{own}</Row>}
      <Row label={say(language, "place")}>
        {roomName(language, person.room)} · {pose}
        {person.held ? ` · ${say(language, "held")}` : ""}
      </Row>
      <Row label={say(language, "holding")}>{person.holding ? names.thing(person.holding) : say(language, "nothing")}</Row>
      {person.with.length > 0 && <Row label={say(language, "with")}>{person.with.map(names.person).join(", ")}</Row>}
      {person.work && <Row label={say(language, "work")}>{person.work.title}</Row>}
    </dl>
  );
}

function Journal({ events, language, names, actions }: { events: WorldEvent[]; actions?: Actions } & Shown) {
  if (!events.length) return <p className={styles.muted}>{say(language, "noEvents")}</p>;
  return (
    <ol className={styles.journal}>
      {[...events].reverse().map((e, n) => (
        <li key={`${e.at}-${n}`}>
          <time>{shipClock(e.at)}</time> {eventText(language, e, names)}
          {actions?.owner && e.key === "moved" && e.params?.id !== undefined && (
            <Button variant="ghost" onClick={() => actions.revert(Number(e.params?.id))}>
              {say(language, "putBack")}
            </Button>
          )}
        </li>
      ))}
    </ol>
  );
}

function People({ world, language, names, actions }: { world: WorldSnapshot; actions: Actions } & Shown) {
  if (!world.people.length) return <p className={styles.muted}>{say(language, "empty")}</p>;
  return (
    <ul className={styles.people}>
      {world.people.map((p) => (
        <li key={p.id}>
          <div className={styles.head}>
            <strong>{p.name}</strong>
            {p.progress && <Badge>{say(language, "levelShort", { n: p.progress.level })}</Badge>}
            {actions.owner && (
              <Button variant="ghost" onClick={() => actions.hold(p.id, !p.held)}>
                {say(language, p.held ? "release" : "hold")}
              </Button>
            )}
          </div>
          <Doing person={p} language={language} names={names} />
        </li>
      ))}
    </ul>
  );
}

/** The captain's muster gathers everybody out of one compartment into another built one. */
function Muster({ world, language, actions }: { world: WorldSnapshot; language: Language; actions: Actions }) {
  const built = [...new Set(world.places.map((p) => p.room))].sort((a, b) => a - b);
  const open = built.filter((room) => !world.alarm?.rooms.includes(room));
  if (!actions.owner || open.length < 2) return null;
  return (
    <section aria-label={say(language, "muster")}>
      <h3>{say(language, "muster")}</h3>
      <div className={styles.head}>
        {open.map((room) => (
          <Button key={room} variant="ghost" onClick={() => actions.muster([room])}>
            {say(language, "musterRoom", { room: roomName(language, room) })}
          </Button>
        ))}
      </div>
    </section>
  );
}

/** The server answers one English phrase; the panel says it in the reader's language, by action and status. */
export function actionErrorText(error: unknown, path: string, language: Language): string {
  const status = error instanceof ApiError ? error.status : 0;
  if (status === 403) return say(language, "captainOnly");
  if (status === 422 && path === "/muster") return say(language, "musterNowhere");
  // The server's 409 is either "the game is paused" or, for the all-clear, "there is no alarm".
  if (status === 409 && error instanceof ApiError && error.code === "paused") return say(language, "shipPaused");
  if (status === 409 && path === "/muster/clear") return say(language, "noAlarm");
  return say(language, "actionFailed");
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
  life?: WorldSnapshot;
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
          <input type="checkbox" checked={life.alive} onChange={(e) => actions.alive(e.target.checked)} />
          {say(language, "aliveSwitch")}
        </label>
      )}
      <section aria-label={say(language, "people")}>
        <h3>{say(language, "people")}</h3>
        <People world={life} language={language} names={names} actions={actions} />
      </section>
      <Muster world={life} language={language} actions={actions} />
      <section aria-label={say(language, "journal")}>
        <h3>{say(language, "journal")}</h3>
        <Journal events={life.events.slice(-30)} language={language} names={names} actions={actions} />
      </section>
    </div>
  );
}

function Card({ person, world, language, names }: { person?: WorldPerson; world?: WorldSnapshot } & Shown) {
  if (!person) return <p className={styles.muted}>{say(language, "noPerson")}</p>;
  const lately = (world?.events ?? []).filter((e) => e.who === person.id).slice(-5);
  return (
    <>
      <Character person={person} language={language} />
      <Doing person={person} language={language} names={names} />
      <section className={styles.profile} aria-label={say(language, "lately")}>
        <h3>{say(language, "lately")}</h3>
        <Journal events={lately} language={language} names={names} />
      </section>
      <BiographySection bio={person.biography} language={language} names={names} />
      <ProgressSection progress={person.progress} language={language} names={names} />
    </>
  );
}

export default function View(props: Props) {
  const { language } = useLocale();
  const { endpoint, life: given, onChange, owner = false, memberId, directory } = props;
  const [feed, setFeed] = useState<FeedState>({});
  const [actionError, setActionError] = useState<string>();
  const handle = useRef<ReturnType<typeof createFeed> | undefined>(undefined);
  const [tick, setTick] = useState(0);

  useEffect(() => {
    if (given || props.aboard || !endpoint) return;
    const f = createFeed(endpoint, (path) => api<WorldSnapshot | undefined>(path), setFeed);
    handle.current = f;
    void f.poll();
    const timer = setInterval(() => void f.poll(), 1500);
    return () => {
      clearInterval(timer);
      f.stop();
      handle.current = undefined;
    };
  }, [endpoint, given === undefined, props.aboard]);

  const [adopted, setAdopted] = useState<WorldSnapshot>();
  const life = given && adopted && adopted.revision > given.revision ? adopted : (given ?? feed.snapshot);
  const [block, setBlock] = useState<string>();
  const [profile, setProfile] = useState<MemberProfile | null>();
  useEffect(() => {
    if (!memberId || !endpoint) return;
    let alive = true;
    setBlock(undefined);
    setProfile(undefined);
    api<{ text?: string; profile?: MemberProfile }>(`${endpoint}/character/${encodeURIComponent(memberId)}?lang=${encodeURIComponent(language)}`)
      .then((r) => {
        if(alive) {
          setBlock(r?.text);
          setProfile(r?.profile ?? null);
        }
      })
      .catch(() => {
        if (alive) setProfile(null);
      });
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
  const clockSeconds = life && !life.paused && tick ? anchor.current.seconds + (Date.now() - anchor.current.at) / 1000 : life?.seconds;

  const post = useCallback(
    async (path: string, body: object) => {
      if (!endpoint) return;
      try {
        const next = await api<WorldSnapshot>(`${endpoint}${path}`, { method: "POST", body: JSON.stringify(body) });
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
    alive: (enabled) => void post("/initiative", { enabled }),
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
    return (
      <div className={styles.card}>
        {error && <Notice error>{error}</Notice>}
        {props.aboard && !profile && (
          <p className={styles.muted}>{say(language, profile === null ? "noPerson" : "loading")}</p>
        )}
        {props.aboard ? (profile?.id===memberId && <>
          <Character person={profile} language={language}/>
          <BiographySection bio={profile.biography} language={language} names={namesFor(undefined,language,directory)}/>
          <ProgressSection progress={profile.progress} language={language} names={namesFor(undefined,language,directory)}/>
        </>) : <Card person={life?.people.find((p) => p.id === memberId)} world={life} language={language} names={namesFor(life, language, directory)} />}
        <AgentBlock text={block} language={language} />
      </div>
    );
  }
  return <LifePanel life={life} language={language} directory={directory} actions={actions} clockSeconds={clockSeconds} error={error} retry={retry} />;
}
