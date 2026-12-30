import { useState } from "react";
import { Armchair, BedDouble, Boxes, Coffee, Move, Plus, Snowflake, Table2, Vault } from "lucide-react";
import { Button, Field, Select, Tabs } from "#controls";
import { currentLanguage, formatNumber } from "#locale";
import { firstItem, itemCatalog, itemName, type Item, type ItemKind } from "./items";
import { needMaterials, tr } from "./labels";
import type { YardProps } from "./view";
import s from "./builder.module.css";

const types = ["Все", "Мебель", "Оборудование", "Быт"] as const;
type Group = typeof types[number];
const shelves = {
  table: ["Мебель", Table2, "Столы столик"],
  seat: ["Мебель", Armchair, "Кресла стул стулья"],
  bed: ["Мебель", BedDouble, "Кровати койки"],
  locker: ["Мебель", Vault, "Шкафы шкафчики"],
  cup: ["Быт", Coffee, "Чашки кружка кружки посуда"],
  cryo: ["Оборудование", Snowflake, "Криокапсулы крио капсулы"],
} as const;

export function matchesItem(kind: ItemKind, group: Group, query: string) {
  const [category, , words] = shelves[kind];
  if (group !== "Все" && category !== group) return false;
  return [itemName(kind), tr(category), tr(words)].join(" ").toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
}

type Stock = NonNullable<YardProps["items"]>;
type Rooms = NonNullable<YardProps["rooms"]>;
type Props = { stock: Stock; rooms: Rooms; credits: number; paused?: boolean; back?: () => void };

function placementIssue(stock: Stock, kind: ItemKind, credits: number, room?: number, item?: Item) {
  const { price } = itemCatalog[kind];
  if (!item && credits < price) return needMaterials(price - credits);
  if (!room) return;
  if (kind === "cup" && !stock.owned.some((i) => i.kind === "table" && i.room === room))
    return tr("Сначала поставьте стол.");
  const floor = stock.floors?.find((r) => r.id === room);
  if (stock.floors && (!floor || !firstItem(stock.owned, kind, floor, item?.id))) return tr("Нет места");
}

function Piece({ kind, room, item, stock, credits, paused, rooms }: Props & {
  kind: ItemKind; room?: number; item?: Item;
}) {
  const { w, d, price } = itemCatalog[kind];
  const [, Icon] = shelves[kind];
  const issue = placementIssue(stock, kind, credits, room, item);
  const source = item && rooms.find((r) => r.id === item.room);
  const size = [w, d].map((n) => formatNumber(n, currentLanguage())).join(" × ") + " " + tr("м");
  return (
    <div className={s.piece}>
      <Icon aria-hidden size={25} />
      <div>
        <strong>{itemName(kind)} {item && "· " + item.id}</strong>
        <small>{source?.name ?? size}</small>
      </div>
      {!item && <span><Boxes size={15} aria-label={tr("Материалы")} />{price}</span>}
      {room !== undefined && <Button onClick={() => stock.order(kind, room, item?.id)}
        disabled={!!paused || !!issue} aria-label={itemName(kind) + " · " + (issue ?? (item ? tr("Переместить") : tr("Разместить")))}>
        {issue ?? (item ? <><Move aria-hidden />{tr("Переместить")}</> : <><Plus aria-hidden />{tr("Разместить")}</>)}
      </Button>}
    </div>
  );
}

export function ItemShop(props: Props) {
  const { stock, rooms } = props;
  const [room, select] = useState<number>();
  const [group, filter] = useState<Group>("Все");
  const [query, search] = useState("");
  const destination = rooms.find(({ id }) => room === id)?.id ?? rooms[0]?.id;
  const matches = (kind: ItemKind) => matchesItem(kind, group, query);
  const kinds = (Object.keys(shelves) as ItemKind[]).filter(matches);
  const owned = stock.owned.filter(({ kind }) => matches(kind));
  return (
    <div className={s.scroll}>
      <div className={s.settings}>
        <Field label={tr("Найти предмет")} type="search" value={query} onChange={(e) => search(e.target.value)} />
        {destination && (
          <div className={s.destination}>
            <span>{tr("Куда поставить")}</span>
            <Select aria-label={tr("Куда поставить")} value={String(destination)} onChange={(v) => select(Number(v))}
              options={rooms.map((r) => ({ value: String(r.id), label: r.name }))} />
          </div>
        )}
      </div>
      {!destination && (
        <div className={s.prerequisite}>
          <p role="status">{tr("Сначала постройте отсек")}</p>
          {props.back && <Button onClick={props.back}>{tr("К отсекам")}</Button>}
        </div>
      )}
      <Tabs aria-label={tr("Предметы")} className={s.groups}>
        {types.map((key) => (
          <button type="button" key={key} onClick={() => filter(key)} aria-pressed={key === group}>{tr(key)}</button>
        ))}
      </Tabs>
      <div className={s.shop}>
        {kinds.map((kind) => <Piece key={kind} {...props} kind={kind} room={destination} />)}
      </div>
      {!kinds.length && <p role="status">{tr("Подходящих предметов нет.")}</p>}
      {!!owned.length && (
        <>
          <h2>{tr("В наличии")}</h2>
          <div className={s.shop}>
            {owned.map((item) => <Piece key={item.id} {...props} kind={item.kind} room={destination} item={item} />)}
          </div>
        </>
      )}
    </div>
  );
}
