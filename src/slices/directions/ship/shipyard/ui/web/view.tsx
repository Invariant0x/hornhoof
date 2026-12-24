import { Button, CutFrame } from "#controls";
import { tr } from "./labels";
import { useEffect, useState } from "react";
import { ArrowLeft, Boxes, Check, Focus, Move, LockKeyhole, Search, X } from "lucide-react";
import type { Feature } from "@contract";
import { canOrder, describe, lockReason, state, valid } from "./catalog";
import styles from "./yard.module.css";
export { cost, milestones } from "./catalog";
type Room = { id: number; name: string };
export type YardProps = Partial<Feature> & {
  rooms?: readonly Room[];
  built?: readonly number[];
  available?: readonly number[];
  selected?: number;
  onSelect?: (id: number) => void;
  onBuild?: (id: number) => void;
  onInspect?: (id: number) => void;
  onRearrange?: () => void;
  onClose?: () => void;
  paused?: boolean;
  job?: { id: number; progress: number; stage: string };
  credits?: number;
  milestones?: number;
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
export default function View({
  rooms = [],
  built = [],
  available = [],
  selected,
  onSelect,
  onBuild,
  onInspect,
  onRearrange,
  onClose,
  job,
  paused = false,
  credits = 0,
  milestones = 0,
  rewardHint,
  neighbours = {},
}: YardProps) {
  const [filter, setFilter] = useState<Filter>("all");
  const [query, search] = useState("");
  const [showDetail, expand] = useState(false);
  const [pick, choose] = useState<number>();
  const safeCredits = Number.isFinite(credits) ? Math.max(0, Math.floor(credits)) : 0;
  const safeMilestones = Number.isFinite(milestones) ? Math.max(0, Math.floor(milestones)) : 0;
  const validRooms = rooms.filter((room) => valid(room.id));
  const orderable = validRooms.filter((room) => canOrder(room.id, built, available, credits, milestones));
  const orderableIds = new Set(orderable.map((room) => room.id));
  const builtRooms = validRooms.filter((room) => built.includes(room.id));
  const source = filter === "all" ? validRooms : filter === "open" ? orderable : builtRooms;
  const list = source.filter((room) =>
    [room.name, describe(room.id, built).name, describe(room.id, built).department]
      .join(" ")
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const room =
    list.find((r) => r.id === (selected ?? pick)) ?? list.find((r) => orderableIds.has(r.id)) ?? list[0];
  const entry = room ? describe(room.id, built) : null;
  const status = room ? state(room.id, built, available, credits, paused, milestones) : null;
  const detailReason = room ? lockReason(room.id, built, available, credits, milestones) : null;
  const roomOwned = room ? built.includes(room.id) : false;
  const missing = status === tr("Нет стыка");
  const inspect = status === tr("На борту") && !!onInspect;
  const attached = room ? (neighbours[room.id] ?? []) : [];
  const links = attached.filter((id) => missing || built.includes(id)).map((id) => describe(id, built).name);
  useEffect(() => {
    if (room && selected !== undefined && room.id !== selected) onSelect?.(room.id);
  }, [room?.id, selected, onSelect]);
  if (job) {
    const value = Math.min(100, Math.max(0, Math.floor(job.progress * 100)));
    const obj = rooms.find((r) => r.id === job.id);
    return (
      <section className={styles.work} aria-label={tr("Сборка отсека")}>
        {obj && <Render room={obj} built={built} />}
        <div>
          <strong>{obj?.name ?? describe(job.id, built).name}</strong>
          <span>
            {paused ? tr("Пауза · ") : ""}
            {job.stage} · {value}%
          </span>
          <progress aria-label={tr("Строительство")} max="100" value={value} aria-valuenow={value} />
        </div>
        <button type="button" aria-label={tr("Скрыть верфь")} onClick={onClose}>
          <X size={19} />
        </button>
      </section>
    );
  }
  return (
    <div className={styles.yard} data-detail={showDetail && !!room}>
      <div className={styles.head}>
        <div role="group" aria-label={tr("Отсеки")} className={styles.filters}>
          {filters().map(([id, title]) => (
            <button
              key={id}
              type="button"
              onClick={() => {
                setFilter(id);
                expand(false);
              }}
              aria-pressed={filter === id}
            >
              {title}{" "}
              <small>{(id === "all" ? validRooms : id === "open" ? orderable : builtRooms).length}</small>
            </button>
          ))}
        </div>
        <label>
          <Search size={16} />
          <input
            aria-label={tr("Найти отсек")}
            placeholder={tr("Найти отсек")}
            type="search"
            value={query}
            onChange={(e) => {
              search(e.target.value);
              expand(false);
            }}
          />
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
      <div className={styles.content}>
        <div className={styles.grid} role="group" aria-label={tr("Каталог отсеков")}>
          {list.map((r) => {
            const d = describe(r.id, built),
              owned = built.includes(r.id),
              reason = lockReason(r.id, built, available, credits, milestones);
            return (
              <CutFrame
                as="button"
                key={r.id}
                className={styles.tile}
                data-locked={reason ? "true" : undefined}
                type="button"
                aria-pressed={room?.id === r.id}
                aria-label={r.name}
                onClick={() => {
                  choose(r.id);
                  onSelect?.(r.id);
                  expand(true);
                }}
              >
                <span className={styles.code}>{String(r.id).padStart(2, "0")}</span>
                <span className={styles.artWrap}>
                  <Render room={r} built={built} />
                  {reason && (
                    <span className={styles.caution}>
                      <span className={styles.cautionText}>
                        <LockKeyhole size={11} aria-hidden />
                        <span>{reason.text}</span>
                      </span>
                    </span>
                  )}
                </span>
                <span className={styles.tileLabel}>
                  <b>{d.name}</b>
                  {owned ? (
                    <Check size={17} className={styles.ownedIcon} aria-label={tr("На борту")} />
                  ) : (
                    <span className={reason ? styles.priceMuted : undefined}>
                      <Boxes size={14} aria-hidden />
                      {d.price}
                    </span>
                  )}
                </span>
              </CutFrame>
            );
          })}
          {!list.length && (
            <p className={styles.empty}>
              {query ? tr("Подходящих отсеков нет.") : tr("Здесь пока нет отсеков.")}
            </p>
          )}
        </div>
        {room && entry && (
          <section className={styles.detail} aria-label={tr("Выбранный отсек")}>
            <button type="button" className={styles.back} onClick={() => expand(false)}>
              <ArrowLeft size={16} />
              {tr("Все отсеки")}
            </button>
            <div className={styles.figure} data-locked={detailReason ? "true" : undefined}>
              <div className={styles.artWrap}>
                <Render room={room} built={built} large />
                {detailReason && (
                  <span className={styles.caution}>
                    <span className={styles.cautionText}>
                      <LockKeyhole size={12} aria-hidden />
                      <span>{detailReason.text}</span>
                    </span>
                  </span>
                )}
              </div>
            </div>
            <small>{entry.department}</small>
            <h2>{room.name}</h2>
            <p>{entry.text}</p>
            {links.length > 0 && roomOwned && (
              <div className={styles.links}>
                <span>
                  {missing
                    ? tr("Сначала нужен один из отсеков")
                    : roomOwned
                      ? tr("Соседние отсеки")
                      : tr("Стыковка с отсеком")}
                </span>
                <b>{links.join(" · ")}</b>
              </div>
            )}
            {!roomOwned && (
              <div className={styles.requirements}>
                {entry.milestones > 0 && (
                  <div className={styles.reqRow} data-met={safeMilestones >= entry.milestones}>
                    <span>{tr("Цели")}</span>
                    <b>
                      {safeMilestones} / {entry.milestones}
                    </b>
                  </div>
                )}
                <div className={styles.reqRow} data-met={safeCredits >= entry.price}>
                  <span>{tr("Материалы")}</span>
                  <b>
                    <Boxes size={14} aria-hidden />
                    {safeCredits} / {entry.price}
                  </b>
                </div>
              </div>
            )}
            <button
              className={styles.build}
              type="button"
              aria-label={
                inspect
                  ? tr("Показать на корабле · ") + room.name
                  : status === tr("Построить")
                    ? tr("Примерить ") + room.name
                    : (detailReason?.text ?? status ?? undefined)
              }
              disabled={!inspect && (status !== tr("Построить") || !onBuild)}
              onClick={() => (inspect ? onInspect?.(room.id) : onBuild?.(room.id))}
            >
              {inspect ? (
                <Focus size={18} />
              ) : status === tr("На борту") ? (
                <Check size={18} />
              ) : detailReason ? (
                <LockKeyhole size={17} />
              ) : null}
              {inspect
                ? tr("Показать на корабле")
                : status === tr("Построить")
                  ? tr("Примерить")
                  : (detailReason?.text ?? status)}
              {!roomOwned && (
                <span>
                  <Boxes size={16} />
                  {entry.price}
                </span>
              )}
            </button>
          </section>
        )}
      </div>
    </div>
  );
}
