import { useEffect, useState } from "react";
import type { LifeProps } from "@contract";
import { api } from "#api";
import { useLocale } from "#locale";
import type { WorldEvent, WorldPerson, WorldSnapshot } from "../../contract/world";
import { eventText, roomName, say, shipClock, word, type Names } from "./labels";
import { BiographySection, ProgressSection } from "./profile";
import styles from "./routines.module.css";

type Language = ReturnType<typeof useLocale>["language"];
type MemberProfile = Pick<WorldPerson,"id"|"traits"|"progress"|"biography">;
type Props = LifeProps & { aboard?: boolean; life?: WorldSnapshot };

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
      </Row>
      <Row label={say(language, "holding")}>{person.holding ? names.thing(person.holding) : say(language, "nothing")}</Row>
      {person.with.length > 0 && <Row label={say(language, "with")}>{person.with.map(names.person).join(", ")}</Row>}
      {person.work && <Row label={say(language, "work")}>{person.work.title}</Row>}
    </dl>
  );
}

function Journal({ events, language, names }: { events: WorldEvent[] } & Shown) {
  if (!events.length) return <p className={styles.muted}>{say(language, "noEvents")}</p>;
  return (
    <ol className={styles.journal}>
      {[...events].reverse().map((e, n) => (
        <li key={`${e.at}-${n}`}>
          <time>{shipClock(e.at)}</time> {eventText(language, e, names)}
        </li>
      ))}
    </ol>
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

export default function View({ endpoint, life, memberId, directory, aboard }: Props) {
  const { language } = useLocale();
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
  if (!memberId) return null;
  return (
    <div className={styles.card}>
      {aboard && !profile && (
        <p className={styles.muted}>{say(language, profile === null ? "noPerson" : "loading")}</p>
      )}
      {aboard ? (profile?.id===memberId && <>
        <Character person={profile} language={language}/>
        <BiographySection bio={profile.biography} language={language} names={namesFor(undefined,language,directory)}/>
        <ProgressSection progress={profile.progress} language={language} names={namesFor(undefined,language,directory)}/>
      </>) : <Card person={life?.people.find((p) => p.id === memberId)} world={life} language={language} names={namesFor(life, language, directory)} />}
      <AgentBlock text={block} language={language} />
    </div>
  );
}
