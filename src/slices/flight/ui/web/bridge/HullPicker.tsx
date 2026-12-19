import { CutFrame } from "#controls";
import { tr } from "./labels";
import { useEffect, useId, useRef, useState, type CSSProperties } from "react";
import { Blocks, Layers, RadioTower, Search, Settings, Snowflake, Telescope, UserPlus, Vault, Info, Compass, LogOut } from "lucide-react";
import type { ContextPage } from "./Bridge";
import { order, rooms } from "./plan";
import styles from "./Bridge.module.css";

const presets = [1, 4, 12, order.length];
const names = () => order.map((id) => rooms.find((room) => room.id === id)!.name);

// Only an explicitly opened URL requests a different starting arrangement.
export function linkedCount() {
  const count = Number(window.location.hash.slice(1));
  return /^#\d+$/.test(window.location.hash) && count >= 1 && count <= order.length ? count : 4;
}

export type Navigation = "start" | "about" | "settings" | "vault" | "skills" | "research" | "signals" | "pathfinding" | "hulls" | "ark" | "awakening" | "crew" | "tasks";
type Props = {
  account?: { name: string; owner: boolean; logout: () => void };
  busy: boolean;
  built: readonly number[];
  navigate: (screen: Navigation) => void;
  inspect: () => void;
  contextPage?: ContextPage;
  name: string;
  count: number;
  onChange: (next: number) => void;
};

export default function HullPicker({
  account,
  busy,
  built,
  name,
  count,
  onChange,
  contextPage,
  inspect,
  navigate,
}: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const slider = useRef<HTMLInputElement>(null);
  const id = useId();
  useEffect(() => {
    if (!open) return;
    slider.current?.focus({ preventScroll: true });
    const dismiss = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      setOpen(false);
      trigger.current?.focus({ preventScroll: true });
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  const position = (count - 1) / (order.length - 1);
  return (
    <div ref={root}>
      <button
        className={styles.hullToggle}
        type="button"
        ref={trigger}
        aria-label={name}
        title={name + tr(" · Корабль и настройки")}
        aria-expanded={open}
        aria-controls={id}
        aria-haspopup="dialog"
        onClick={() => setOpen(!open)}
      >
        <CutFrame>{name.trim().slice(0, 1).toUpperCase()}</CutFrame>
      </button>
      {open && (
        <section id={id} className={styles.hullPicker} role="dialog" aria-label={tr("Состав корабля")}>
          <div className={styles.menuHead}>
            <strong>{name}</strong>
            <small>{account?.name ?? tr("Киль · Демо")}</small>
          </div>
          {!account && (
            <>
              <label title={tr("Быстрый просмотр готовых конфигураций")}>
                <span>{tr("Отсеки")}</span>
                <span>
                  <strong>{count}</strong> / {order.length}
                </span>
                <input
                  disabled={busy}
                  ref={slider}
                  type="range"
                  min="1"
                  max={order.length}
                  step="1"
                  value={count}
                  aria-label={tr("Отсеки")}
                  aria-valuetext={count + tr(" из ") + order.length + " · " + names()[count - 1]}
                  onChange={(e) => onChange(e.currentTarget.valueAsNumber)}
                  style={{ "--progress": position * 100 + "%" } as CSSProperties}
                />
              </label>
              <div className={styles.stops}>
                {presets.map((n) => (
                  <button
                    type="button"
                    disabled={busy}
                    key={n}
                    aria-pressed={n === count}
                    onClick={() => onChange(n)}
                  >
                    {n}
                  </button>
                ))}
              </div>
              <p aria-live="polite">
                {busy ? tr("Идёт сборка") : rooms.find((r) => r.id === built.at(-1))?.name}
              </p>
              <button
                type="button"
                className={styles.inspectCabin}
                disabled={busy}
                onClick={() => {
                  setOpen(false);
                  inspect();
                }}
              >
                <svg
                  aria-hidden="true"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.6"
                >
                  <path d="M3 9V5L5 3H9M15 3H19L21 5V9M21 15V19L19 21H15M9 21H5L3 19V15M8 12L12 8L16 12 12 16Z" />
                </svg>
                {tr("Крупный план кабины")}
              </button>
            </>
          )}
          <div className={styles.menuLinks}>
            {contextPage && (
              <button
                type="button"
                className={styles.contextPage}
                onClick={() => {
                  setOpen(false);
                  contextPage.open();
                }}
              >
                {contextPage.icon}
                {contextPage.label}
              </button>
            )}
            {(
              [
                ["skills", tr("Блоки навыков"), Blocks],
                ["research", tr("Обзоры"), Search],
                ["signals", tr("Связь"), RadioTower],
                ["pathfinding", tr("Разведка"), Telescope],
                ["hulls", tr("Корпус"), Layers],
                ["ark", tr("Ковчег"), Snowflake],
                ["awakening", tr("Пробуждение"), UserPlus],
                ["vault", tr("Хранилище"), Vault],
                ["settings", tr("Настройки"), Settings],
                ["about", tr("О программе"), Info],
                ["start", tr("Изменить цель"), Compass],
              ] as const
            )
              .filter(([key]) => !account || account.owner || key !== "start")
              .map(([key, title, Icon]) => (
                <button
                  type="button"
                  key={key}
                  onClick={() => {
                    setOpen(false);
                    navigate(key);
                  }}
                >
                  <Icon />
                  {title}
                </button>
              ))}
            {account && (
              <button type="button" onClick={account.logout}>
                <LogOut />
                {tr("Выйти")}
              </button>
            )}
          </div>
        </section>
      )}
    </div>
  );
}
