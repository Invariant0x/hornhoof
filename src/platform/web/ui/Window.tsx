import { useEffect, useRef, type ReactNode } from "react";
import { useCopy } from "#locale";
import { X } from "lucide-react";
import { Back } from "./Back";
import { Modal } from "./Modal";
import s from "./window.module.css";

type Props = {
  title: string;
  size?: "large" | "medium" | "note";
  children: ReactNode;
  onClose: () => void;
  back?: () => void;
};

export function Window({ title, children, onClose, size = "large", back }: Props) {
  const text = useCopy({
    en: { close: "Close" },
    ru: { close: "Закрыть окно" },
    "pt-BR": { close: "Fechar" },
  });
  const screen = size === "large" || size === "medium";
  const dismiss = useRef(back ?? onClose);
  dismiss.current = back ?? onClose;
  useEffect(() => {
    if (!screen) return;
    const key = (e: KeyboardEvent) => {
      if (
        e.key === "Escape" &&
        !e.defaultPrevented &&
        !(document.activeElement instanceof HTMLSelectElement)
      ) {
        dismiss.current();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [screen]);
  if (screen)
    return (
      <section className={s.screen} data-size={size} aria-label={title}>
        <div className={s.content}>
          {back && (
            <Back className={s.return} onClick={back} />
          )}
          <div className={s.surface}>{children}</div>
        </div>
      </section>
    );
  return (
    <Modal aria-labelledby="current-title" className={s.window} data-size={size} onClose={() => dismiss.current()}>
      <div className={s.frame}>
        <header className={s.head}>
          {back ? (
            <Back compact className={s.icon} onClick={back} />
          ) : (
            <i />
          )}
          <h1 id="current-title">{title}</h1>
          <div className={s.spacer} />
          <button type="button" className={s.icon} onClick={onClose} aria-label={text.close}>
            <X />
          </button>
        </header>
        <div className={s.body}>{children}</div>
      </div>
    </Modal>
  );
}
