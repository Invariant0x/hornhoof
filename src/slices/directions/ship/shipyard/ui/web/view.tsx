import { Button, CutFrame } from "#controls";
import { tr } from "./labels";
import { useEffect, useState } from "react";
import { ArrowLeft, Boxes, Check, Focus, Move, LockKeyhole, Search, X } from "lucide-react";
import type { Feature } from "@contract";
import type { Item, ItemKind, ItemRoom } from "./items";
import { Builder } from "./builder";
import { canOrder, describe, lockReason, state, valid } from "./catalog";
import styles from "./yard.module.css";
export { cost } from "./catalog";
type Room = { id: number; name: string };
export type YardProps = Partial<Feature> & {
  rooms?: readonly Room[];
  built?: readonly number[];
  available?: readonly number[];
  selected?: number;
  onSelect?: (id: number) => void;
  onBuild?: (id: number) => void;
  fitted?: boolean;
  items?: { owned: readonly Item[]; floors?: readonly ItemRoom[]; order: (kind: ItemKind, room: number, id?: number) => void };
  onInspect?: (id: number) => void;
  onRearrange?: () => void;
  onClose?: () => void;
  paused?: boolean;
  job?: { id: number; progress: number; stage: string };
  credits?: number;
  rewardHint?: string;
  neighbours?: Readonly<Record<number, readonly number[]>>;
};

// The sheet contains actual cutaway renders. Four supplementary cells show
// the different equipment when the galley and dining room have moved out.
export function cell(id: number, built: readonly number[]) {
  const kitchen = built.includes(11),
    mess = built.includes(12);
  if (id === 1 && (kitchen || mess)) return kitchen ? (mess ? 28 : 26) : 27;
  return id === 10 && mess ? 29 : id - 1;
}
function Render({ room, built, large = false }: { room: Room; built: readonly number[]; large?: boolean }) {
  const n = cell(room.id, built);
  return (
    <span
      className={styles.art}
      role={large ? "img" : undefined}
      aria-label={large ? room.name : undefined}
      style={{ backgroundPosition: (n % 6) * 20 + "% " + Math.floor(n / 6) * 25 + "%" }}
    />
  );
}
type Filter = "all" | "open" | "built";
const filters = () =>
  [
    ["all", tr("Все")],
    ["open", tr("Доступны")],
    ["built", tr("На борту")],
  ] as const;
export default function View(props: YardProps) {
  if (props.job) return <Progress {...props} job={props.job} />;
  if (props.fitted) return <Builder {...props}>{(room) => <Render room={room} built={[]} />}</Builder>;
  return <Catalog {...props} />;
}

type Overview = Record<Filter, readonly Room[]>;

function Progress({ rooms = [], built = [], job, fitted, paused, onClose }: YardProps & {
  job: NonNullable<YardProps["job"]>;
}) {
  const value = Math.min(100, Math.max(0, Math.floor(job.progress * 100)));
  const obj = rooms.find((r) => r.id === job.id);
  return (
    <section className={styles.work} aria-label={tr("Сборка отсека")}>
      {obj && <Render room={obj} built={fitted ? [] : built} />}
      <div>
        <strong>{obj?.name ?? describe(job.id, built).name}</strong>
        <span>{paused ? tr("Пауза · ") : ""}{job.stage} · {value}%</span>
        <progress aria-label={tr("Строительство")} max="100" value={value} aria-valuenow={value} />
      </div>
      <button type="button" aria-label={tr("Скрыть верфь")} onClick={onClose}><X size={19} /></button>
    </section>
  );
}

function CatalogHead({ yard, groups, filter, query, setFilter, search }: {
  yard: YardProps; groups: Overview; filter: Filter; query: string;
  setFilter: (id: Filter) => void; search: (query: string) => void;
}) {
  const { credits = 0, onRearrange, paused, rewardHint } = yard;
  return (
    <div className={styles.head}>
      <div role="group" aria-label={tr("Отсеки")} className={styles.filters}>
        {filters().map(([id, title]) => (
          <button key={id} type="button" onClick={() => setFilter(id)} aria-pressed={filter === id}>
            {title} <small>{groups[id].length}</small>
          </button>
        ))}
      </div>
      <label>
        <Search size={16} />
        <input aria-label={tr("Найти отсек")} placeholder={tr("Найти отсек")} type="search"
          value={query} onChange={(e) => search(e.target.value)} />
      </label>
      <div className={styles.resources}>
        <span className={styles.funds}>
          {onRearrange && (
            <Button className={styles.refit} variant="ghost" disabled={paused}
              aria-label={tr("Расстановка")} title={tr("Расстановка")} onClick={onRearrange}>
              <Move size={17} aria-hidden /> <span>{tr("Расстановка")}</span>
            </Button>
          )}
          <Boxes size={18} aria-hidden /> <span>{tr("Материалы")}</span> <strong>{credits}</strong>
        </span>
        {rewardHint && <small title={rewardHint}>{rewardHint}</small>}
      </div>
    </div>
  );
}

function Illustration({ room, yard, large = false }: { room: Room; yard: YardProps; large?: boolean }) {
  const { built = [], available = [], credits = 0 } = yard;
  const reason = lockReason(room.id, built, available, credits);
  return (
    <span className={styles.artWrap}>
      <Render room={room} built={built} large={large} />
      {reason && (
        <span className={styles.caution}>
          <span className={styles.cautionText}>
            <LockKeyhole size={large ? 12 : 11} aria-hidden /><span>{reason.text}</span>
          </span>
        </span>
      )}
    </span>
  );
}

function Card({ room, yard, current, pick }: { room: Room; yard: YardProps; current: boolean; pick: () => void }) {
  const { built = [], available = [], credits = 0 } = yard;
  const d = describe(room.id, built);
  const reason = lockReason(room.id, built, available, credits);
  return (
    <CutFrame as="button" className={styles.tile} type="button" aria-pressed={current}
      data-locked={reason ? "true" : undefined} aria-label={room.name} onClick={pick}>
      <span className={styles.code}>{String(room.id).padStart(2, "0")}</span>
      <Illustration room={room} yard={yard} />
      <span className={styles.tileLabel}>
        <b>{d.name}</b>
        {built.includes(room.id) ? (
          <Check size={17} className={styles.ownedIcon} aria-label={tr("На борту")} />
        ) : (
          <span className={reason ? styles.priceMuted : undefined}><Boxes size={14} aria-hidden />{d.price}</span>
        )}
      </span>
    </CutFrame>
  );
}

function Action({ room, yard, price }: { room: Room; yard: YardProps; price: number }) {
  const { built = [], available = [], credits = 0, paused = false, onInspect, onBuild } = yard;
  const status = state(room.id, built, available, credits, paused);
  const reason = lockReason(room.id, built, available, credits);
  const aboard = built.includes(room.id);
  const inspect = aboard && !!onInspect;
  const build = status === tr("Построить");
  const label = inspect ? tr("Показать на корабле") : build ? tr("Примерить") : (reason?.text ?? status);
  const accessibility = inspect ? tr("Показать на корабле · ") + room.name : build ? tr("Примерить ") + room.name : label;
  return (
    <button className={styles.build} type="button" aria-label={accessibility}
      disabled={!inspect && !(build && onBuild)} onClick={() => inspect ? onInspect(room.id) : onBuild?.(room.id)}>
      {inspect ? <Focus size={18} /> : aboard ? <Check size={18} /> : !build && reason && <LockKeyhole size={17} />}
      {label}
      {!aboard && <span><Boxes size={16} />{price}</span>}
    </button>
  );
}

function Detail({ room, yard, close }: { room: Room; yard: YardProps; close: () => void }) {
  const { built = [], available = [], credits = 0, neighbours = {} } = yard;
  const entry = describe(room.id, built);
  const reason = lockReason(room.id, built, available, credits);
  const safeCredits = Number.isFinite(credits) ? Math.max(0, Math.floor(credits)) : 0;
  const links = (neighbours[room.id] ?? []).filter((id) => built.includes(id)).map((id) => describe(id, built).name);
  const aboard = built.includes(room.id);
  return (
    <section className={styles.detail} aria-label={tr("Выбранный отсек")}>
      <button type="button" className={styles.back} onClick={close}>
        <ArrowLeft size={16} />{tr("Все отсеки")}
      </button>
      <div className={styles.figure} data-locked={reason ? "true" : undefined}>
        <Illustration room={room} yard={yard} large />
      </div>
      <small>{entry.department}</small>
      <h2>{room.name}</h2>
      <p>{entry.text}</p>
      {links.length > 0 && aboard && (
        <div className={styles.links}><span>{tr("Соседние отсеки")}</span><b>{links.join(" · ")}</b></div>
      )}
      {!aboard && (
        <div className={styles.requirements}>
          <div className={styles.reqRow} data-met={safeCredits >= entry.price}>
            <span>{tr("Материалы")}</span>
            <b><Boxes size={14} aria-hidden />{safeCredits} / {entry.price}</b>
          </div>
        </div>
      )}
      <Action room={room} yard={yard} price={entry.price} />
    </section>
  );
}

function Catalog(yard: YardProps) {
  const { rooms = [], built = [], available = [], selected, onSelect, credits = 0 } = yard;
  const [filter, setFilter] = useState<Filter>("all");
  const [query, search] = useState("");
  const [showDetail, expand] = useState(false);
  const [pick, choose] = useState<number>();
  const all = rooms.filter((room) => valid(room.id));
  const groups = {
    all,
    open: all.filter((room) => canOrder(room.id, built, available, credits)),
    built: all.filter((room) => built.includes(room.id)),
  };
  const list = groups[filter].filter(({ id, name }) => {
    const d = describe(id, built);
    return [name, d.name, d.department].join(" ").toLowerCase().includes(query.trim().toLowerCase());
  });
  const room = list.find((r) => r.id === (selected ?? pick)) ?? list.find((r) => groups.open.includes(r)) ?? list[0];
  useEffect(() => {
    if (room && selected !== undefined && room.id !== selected) onSelect?.(room.id);
  }, [room?.id, selected, onSelect]);
  function show(id: number) {
    choose(id);
    onSelect?.(id);
    expand(true);
  }
  return (
    <div className={styles.yard} data-detail={showDetail && !!room}>
      <CatalogHead yard={yard} groups={groups} filter={filter} query={query}
        setFilter={(id) => { setFilter(id); expand(false); }} search={(text) => { search(text); expand(false); }} />
      <div className={styles.content}>
        <div className={styles.grid} role="group" aria-label={tr("Каталог отсеков")}>
          {list.map((r) => <Card key={r.id} room={r} yard={yard} current={room?.id === r.id} pick={() => show(r.id)} />)}
          {!list.length && <p className={styles.empty}>{query ? tr("Подходящих отсеков нет.") : tr("Здесь пока нет отсеков.")}</p>}
        </div>
        {room && <Detail room={room} yard={yard} close={() => expand(false)} />}
      </div>
    </div>
  );
}
