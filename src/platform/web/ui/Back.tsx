import { ArrowLeft } from "lucide-react";
import type { ComponentPropsWithRef } from "react";
import { useCopy } from "#locale";
import s from "./back.module.css";

/** The way back from a screen: an arrow with its word where there is room, the arrow alone on a phone and
    where `compact` says so. The word names the button either way. */
export function Back({ label, compact = false, className = "", ...props }:
  Omit<ComponentPropsWithRef<"button">, "children" | "type"> & { label?: string; compact?: boolean }) {
  const text = useCopy({ en: { back: "Back" }, ru: { back: "Назад" }, "pt-BR": { back: "Voltar" } });
  const name = label ?? text.back;
  return (
    <button type="button" className={`${s.back} ${className}`} data-compact={compact || undefined}
      aria-label={name} title={compact ? name : undefined} {...props}>
      <ArrowLeft aria-hidden />
      <span>{name}</span>
    </button>
  );
}
