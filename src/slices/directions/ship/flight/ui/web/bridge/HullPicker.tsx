import { CutFrame } from "#controls";
import { tr } from "./labels";
import { useEffect, useId, useRef, useState } from "react";
import { Settings, Vault, Info, LogOut } from "lucide-react";
import { order } from "./plan";
import styles from "./Bridge.module.css";

// Only an explicitly opened URL requests a different starting arrangement.
export function linkedCount() {
  const count = Number(window.location.hash.slice(1));
  return /^#\d+$/.test(window.location.hash) && count >= 1 && count <= order.length ? count : 4;
}

export type Navigation = "about" | "settings" | "vault" | "crew" | "tasks" | "chat";
type Props = {
  account?: { name: string; owner: boolean; logout?: () => void };
  navigate: (screen: Navigation) => void;
  name: string;
  sources?: string;
};

export function ShipMenu({ account, name, navigate }: Props) {
  return (
    <>
      <div className={styles.menuHead}>
        <strong>{name}</strong>
        <small>{account?.name ?? tr("Киль · Демо")}</small>
      </div>
      <div className={styles.menuLinks}>
        {(!account || account.owner) && <button type="button" onClick={() => navigate("vault")}><Vault />{tr("Хранилище")}</button>}
        <button type="button" onClick={() => navigate("settings")}><Settings />{tr("Настройки")}</button>
        <button type="button" onClick={() => navigate("about")}><Info />{tr("О программе")}</button>
        {account?.logout && <button type="button" onClick={account.logout}><LogOut />{tr("Выйти")}</button>}
      </div>
    </>
  );
}

export default function HullPicker({ account, name, navigate, sources }: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLElement>(null);
  const id = useId();
  useEffect(() => {
    if (!open) return;
    menu.current?.querySelector("button")?.focus({ preventScroll: true });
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
        <section ref={menu} id={id} className={styles.hullPicker} role="dialog" aria-label={tr("Меню корабля")}>
          {sources && <a className={styles.sources} href={sources} rel="noopener noreferrer" target="_blank">{tr("Источники 3D")}</a>}
          <ShipMenu
            account={account}
            name={name}
            navigate={(page) => {
              setOpen(false);
              navigate(page);
            }}
          />
        </section>
      )}
    </div>
  );
}
