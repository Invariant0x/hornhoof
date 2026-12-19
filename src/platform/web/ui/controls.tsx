export { default as dialogStyles } from "./dialog.module.css";
export { Window } from "./Window";
import { createElement, type ComponentPropsWithRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from "react";
import styles from "./controls.module.css";
import "./tokens.module.css";

type FrameTag = "button" | "span" | "div" | "label" | "article" | "section" | "a";
export function CutFrame<Tag extends FrameTag = "span">({
  as, className = "", ...props
}: { as?: Tag } & ComponentPropsWithRef<Tag>) {
  return createElement(as ?? "span", { ...props, className: styles.frame + " " + className });
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "ghost" | "danger";
};
export function Button({ variant = "secondary", type = "button", className = "", ...props }: ButtonProps) {
  return <CutFrame as="button" type={type} className={styles.button + " " + className} data-tone={variant} {...props} />;
}
export function Field({
  label,
  hint,
  ...props
}: InputHTMLAttributes<HTMLInputElement> & { label: string; hint?: ReactNode }) {
  return (
    <label className={styles.field}>
      {label}
      <input {...props} />
      {hint && <small>{hint}</small>}
    </label>
  );
}
export function Badge({ children }: { children: ReactNode }) {
  return <span className={styles.badge}>{children}</span>;
}
export function Notice({ children, error = false }: { children: ReactNode; error?: boolean }) {
  if (!children) return null;
  return (
    <div className={styles.notice} role={error ? "alert" : "status"}>
      {children}
    </div>
  );
}

export function BrandMark() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 46 40"
      fill="none"
      stroke="currentColor"
      strokeLinecap="square"
      strokeWidth="1.85"
    >
      <path d="M2 5l5 6 5 1 11-7 11 7 5-1 5-6M10 11v15l13 9 13-9V11M17 14v11m12-11v11M17 19h12" />
    </svg>
  );
}

export { LanguageMenu } from "./LanguageMenu";
export { Select, type SelectOption, type SelectProps } from "./Select";
