import { useEffect, useRef, type ReactNode } from "react";
import { useCopy } from "#locale";
import { X, ArrowLeft } from "lucide-react";
import s from "./window.module.css";

type Props = {
  title: string;
  size?: "large" | "medium" | "note" | "intro";
  children: ReactNode;
  onClose: () => void;
  back?: () => void;
};

export function Window({ title, children, onClose, size = "large", back }: Props) {
  const text = useCopy({
    en: { back: "Back", close: "Close" },
    ru: { back: "Назад", close: "Закрыть окно" },
    "pt-BR": { back: "Voltar", close: "Fechar" },
  });
  const dialog = useRef<HTMLDialogElement>(null);
  const screen = size === "large" || size === "medium";
  const dismiss = useRef(back ?? onClose);
  dismiss.current = back ?? onClose;
  useEffect(() => {
    if (screen) {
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
    }
    const modal = dialog.current!;
    modal.showModal();
    return () => modal.close();
  }, [screen]);
  if (screen)
    return (
      <section className={s.screen} data-size={size} aria-label={title}>
        <div className={s.content}>
          {back && (
            <button type="button" className={s.return} aria-label={text.back} onClick={back}>
              <ArrowLeft size={15} />
              {text.back}
            </button>
          )}
          <div className={s.surface}>{children}</div>
        </div>
      </section>
    );
  return (
    <dialog
      ref={dialog}
      aria-labelledby="current-title"
      className={s.window}
      data-size={size}
      onKeyDown={(e) => {
        if (e.key === "Escape") e.stopPropagation();
      }}
      onCancel={(e) => {
        e.preventDefault();
        dismiss.current();
      }}
      onClick={(e) => {
        if (e.target === dialog.current) dismiss.current();
      }}
    >
      <div className={s.frame}>
        <header className={s.head}>
          {back ? (
            <button className={s.icon} type="button" onClick={back} aria-label={text.back}>
              <ArrowLeft />
            </button>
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
    </dialog>
  );
}
