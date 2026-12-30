import { useState, type ReactNode } from "react";
import { Boxes, Focus } from "lucide-react";
import { Button, CutFrame, SearchField, Tabs } from "#controls";
import keel from "../../contract/keel.json";
import { describe, valid } from "./catalog";
import { ItemShop } from "./shop";
import { tr } from "./labels";
import type { YardProps } from "./view";
import s from "./builder.module.css";

type Rooms = NonNullable<YardProps["rooms"]>;
type Tab = "rooms" | "items" | "aboard";
type Illustration = (room: Rooms[number]) => ReactNode;

const aliases: Readonly<Record<number, string>> = {
  3: "Зал совещаний переговорная собраний конференц-зал",
  16: "Криоотсек криокамера криокомната криокапсулы",
};

function words(text: string) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();
}

export function specialties(rooms: Rooms, group: string, query: string) {
  const terms = words(query).split(/\s+/).filter(Boolean);
  return rooms.flatMap((room) => {
    const entry = describe(room.id, [], {});
    if (group && entry.group !== group) return [];
    const code = String(room.id).padStart(2, "0");
    const names = [code, room.name, entry.name, entry.department, entry.group, tr(aliases[room.id] ?? "")];
    const text = words(names.join(" "));
    return terms.every((term) => text.includes(term)) ? [{ room, entry, code }] : [];
  });
}

function Gallery({ rooms, aboard, choose, illustrate }: {
  rooms: Rooms; aboard: boolean; choose?: (id: number) => void; illustrate: Illustration;
}) {
  const [query, search] = useState("");
  const [group, select] = useState("");
  const groups = [...new Set(rooms.map(({ id }) => describe(id, []).group))];
  const active = groups.includes(group) ? group : "";
  const matches = specialties(rooms, active, query);
  if (!rooms.length) return <p>{tr("Все отсеки уже на борту.")}</p>;
  return (
    <>
      <div className={s.tools}>
        <SearchField label={tr("Найти отсек")} value={query} onChange={search} />
        {groups.length > 1 && (
          <Tabs aria-label={tr("Отделы")} className={s.filters}>
            {["", ...groups].map((name) => (
              <button type="button" key={name} aria-pressed={active === name} onClick={() => select(name)}>
                {name || tr("Все")}
              </button>
            ))}
          </Tabs>
        )}
      </div>
      <div className={s.scroll} key={active + query} role="group" aria-label={tr("Каталог отсеков")}>
        <div className={s.gallery}>
          {matches.map(({ room, entry, code }) => (
            <CutFrame as="button" type="button" className={s.card} key={room.id}
              disabled={!choose} onClick={() => choose?.(room.id)}
              aria-label={room.name} aria-description={entry.text} title={entry.text}>
              <span className={s.number}>{code}</span>
              <span className={s.image}>{illustrate(room)}</span>
              <strong>{room.name}</strong>
              <span className={s.caption}>
                <small>{entry.department}</small>
                {aboard ? <Focus size={17} aria-label={tr("Показать на корабле")} /> : (
                  <span className={s.price}>
                    {tr("от")} <Boxes size={14} aria-label={tr("Материалы")} />{entry.price}
                  </span>
                )}
              </span>
            </CutFrame>
          ))}
        </div>
        {!matches.length && <p role="status">{tr("Подходящих отсеков нет.")}</p>}
      </div>
    </>
  );
}

export function Builder({ onBuild, onInspect, children, rooms = [], built = [], available, items, credits = 0,
  paused, rewardHint }: YardProps & { children: Illustration }) {
  const [tab, open] = useState<Tab>("rooms");
  const aboard = rooms.filter(({ id }) => valid(id) && built.includes(id));
  const unbuilt = rooms.filter(({ id }) => valid(id) && id !== 1 && !built.includes(id));
  const tabs: [Tab, string][] = [["rooms", tr("Отсеки")], ["items", tr("Предметы")], ["aboard", tr("На борту")]];
  const inspecting = tab === "aboard";
  const full = tab === "rooms" && unbuilt.length > 0 && available?.length === 0;
  const preview = paused || full ? undefined : onBuild;
  return (
    <section className={s.builder} aria-label={tr("Верфь")}>
      <div className={s.head}>
        <Tabs aria-label={tr("Верфь")}>
          {tabs.map(([key, label]) => (key !== "items" || items) && (
            <button type="button" key={key} aria-pressed={tab === key} onClick={() => open(key)}>{label}</button>
          ))}
        </Tabs>
        <div className={s.balance}>
          {rewardHint && <small title={rewardHint}>{rewardHint}</small>}
          <Boxes size={18} aria-hidden /> {tr("Материалы")} <b>{credits}</b>
        </div>
      </div>
      {inspecting && onInspect && (
        <Button className={s.hold} onClick={() => onInspect(keel.hold.id)}><Focus aria-hidden />{tr("Склад криокапсул")}</Button>
      )}
      {full && <p role="status" className={s.full}>{tr("На корабле нет места для нового отсека.")}</p>}
      {tab === "items" && items ? (
        <ItemShop stock={items} rooms={aboard.filter(({ id }) => id !== 1)} credits={credits} paused={paused}
          back={() => open("rooms")} />
      ) : (
        <Gallery key={tab} aboard={inspecting} rooms={inspecting ? aboard : unbuilt}
          choose={inspecting ? onInspect : preview} illustrate={children} />
      )}
    </section>
  );
}
