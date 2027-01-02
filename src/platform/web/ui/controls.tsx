export { default as dialogStyles } from "./dialog.module.css";
export { ScreenStrip, Window } from "./Window";
export { Typing } from "./Typing";
export { AtWork, WorkLine, WorkSign, useAtWork } from "./AtWork";
export type { Doing } from "./AtWork";
export { useViewState } from "./viewState";
import { Children, createElement, isValidElement, useState, type ComponentPropsWithRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode, type TextareaHTMLAttributes } from "react";
import { ChevronDown, ChevronRight, X, Check, Copy } from "lucide-react";
import styles from "./controls.module.css";
import dashed from "./dashed.module.css";
import switches from "./switch.module.css";
import commandBox from "./commandBox.module.css";
import { useCopy } from "#locale";
import { submitSecret } from "./secret";
import { CopyButton } from "./CopyButton";
import "./tokens.css";

export { Card, FieldRow } from "./Card";
export { LogList } from "./LogList";
export { DayLabel, MessageFoot, ReceiptMark, clockTime, dayStarts, isWaiting } from "./ChatTime";

/** The dashed frame of a place that is empty or waits to be filled, added beside the place's own class. */
export const dashedFrame = dashed.frame;

type FrameTag = "button" | "span" | "div" | "label" | "article" | "section" | "a" | "dialog";
export function CutFrame<Tag extends FrameTag = "span">({
  as, className = "", ...props
}: { as?: Tag } & ComponentPropsWithRef<Tag>) {
  return createElement(as ?? "span", { ...props, className: styles.frame + " " + className });
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "ghost" | "danger";
};
export function Button({ variant = "secondary", type = "button", className = "", ...props }: ButtonProps) {
  // CSS cannot see text: a button with words beside an icon is marked, so that the icon's empty margin is taken back.
  const parts = Children.toArray(props.children);
  const worded = parts.some((part) => typeof part === "string") && parts.some(isValidElement);
  return <CutFrame as="button" type={type} className={styles.button + " " + className} data-tone={variant} data-worded={worded || undefined} {...props} />;
}
/** A row that is on or off. */
export function Switch({ checked, icon, onClick, disabled, children }: {
  checked: boolean;
  icon: ReactNode;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <Button type="button" variant="ghost" className={switches.switch} role="switch" aria-checked={checked}
      disabled={disabled} onClick={onClick}>
      {icon}
      {children}
      <i aria-hidden />
    </Button>
  );
}
/** The cross that closes a panel, a line or a choice; `label` is what it closes in words. */
export function CloseButton({ label, ...props }: Omit<ButtonProps, "children" | "variant"> & { label: string }) {
  return <Button variant="ghost" aria-label={label} {...props}><X aria-hidden /></Button>;
}
type FieldProps = { label: string; hint?: ReactNode; className?: string } & (
  | ({ multiline?: false } & Omit<InputHTMLAttributes<HTMLInputElement>, "className">)
  | ({ multiline: true } & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "className">)
);
/**
 * A command to run elsewhere, with the button that copies it; without a `line`, what stands there meanwhile. With
 * `onResult` the button copies by itself; without it, it sends the form it stands in and `copied` is the form's to say.
 */
export function CommandBox({ line, label, copyLabel, copied, onResult, busy, children }: {
  line?: string;
  label: string;
  copyLabel: string;
  copied?: boolean;
  onResult?: (ok: boolean) => void;
  busy?: boolean;
  children?: ReactNode;
}) {
  return (
    <div className={commandBox.command} aria-busy={busy}>
      {line === undefined ? children : (
        <>
          <textarea readOnly spellCheck={false} rows={3} aria-label={label} className={commandBox.link} value={line}
            onFocus={(e) => e.currentTarget.select()} />
          {onResult ? (
            <CopyButton value={line} variant="ghost" className={commandBox.copy} aria-label={copyLabel} title={copyLabel} onResult={onResult} />
          ) : (
            <Button type="submit" variant="ghost" className={commandBox.copy} aria-label={copyLabel} title={copyLabel}>
              {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
            </Button>
          )}
        </>
      )}
    </div>
  );
}

/** A link that leads on as the main action: the primary button's look on an address. */
export function ButtonLink({ className = "", ...props }: ComponentPropsWithRef<"a">) {
  return <CutFrame as="a" className={styles.button + " " + className} data-tone="primary" target="_blank" rel="noopener noreferrer" {...props} />;
}
/** A labelled line or, with `multiline`, a text of several lines. `className` is the label's: its place in a layout. */
export function Field({ label, hint, className, multiline, ...props }: FieldProps) {
  return (
    <label className={className ? `${styles.field} ${className}` : styles.field}>
      {label}
      {multiline
        ? <textarea {...(props as TextareaHTMLAttributes<HTMLTextAreaElement>)} />
        : <input {...(props as InputHTMLAttributes<HTMLInputElement>)} />}
      {hint && <small>{hint}</small>}
    </label>
  );
}
/** The field of a secret (a token, a key): a password field, emptied before the value is handed over. */
export function SecretForm({
  label,
  hint,
  submit,
  disabled = false,
  onSubmit,
}: {
  label: string;
  hint?: ReactNode;
  submit: string;
  disabled?: boolean;
  onSubmit: (value: string) => void;
}) {
  const [value, setValue] = useState("");
  return (
    <form
      className={styles.secretForm}
      onSubmit={(e) => {
        e.preventDefault();
        if (!disabled) submitSecret(value, () => setValue(""), onSubmit);
      }}
    >
      <Field label={label} hint={hint} type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} />
      <Button type="submit" variant="primary" disabled={disabled || !value.trim()}>
        {submit}
      </Button>
    </form>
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

const retryWords = { en: { retry: "Try again" }, ru: { retry: "Повторить" }, "pt-BR": { retry: "Tentar de novo" } };

/** What a screen shows until its data came: a quiet line, or what went wrong and, where it can, the way to try again. */
export function Loading({ text, error, onRetry }: { text: string; error?: ReactNode; onRetry?: () => void }) {
  const t = useCopy(retryWords);
  if (!error) return <p className={styles.waiting} role="status">{text}</p>;
  return (
    <div className={styles.failed}>
      <LostLinkIcon />
      <p role="alert">{error}</p>
      {onRetry && <Button onClick={onRetry}>{t.retry}</Button>}
    </div>
  );
}

/** A plug pulled out of its socket: what did not come over the line, and the line that is down. */
function LostLinkIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.75" strokeLinecap="square" strokeLinejoin="miter">
      <path vectorEffect="non-scaling-stroke" transform="rotate(-45 12 12)"
        d="M0 12H3M10 7H6L3 10V14L6 17H10ZM10 10H12M10 14H12M24 12H21M15 7H18L21 10V14L18 17H15Z" />
    </svg>
  );
}

/** Over the screen while the server does not answer: it takes no clicks and leaves by itself. */
export function LostNotice({ text }: { text: string }) {
  return (
    <CutFrame as="div" className={styles.lost} role="alert">
      <LostLinkIcon />
      {text}
    </CutFrame>
  );
}

/** Work that waits for the captain: a warning, not a failure. */
export function HeldNotice({ text }: { text: string }) {
  return (
    <CutFrame as="div" className={styles.held} role="status">
      {text}
    </CutFrame>
  );
}

/** Shared entry to the member settings in both channels. */
export function MemberSettingsIcon(props: ComponentPropsWithRef<"svg">) {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="2" strokeLinecap="square" strokeLinejoin="miter" {...props}>
      <path d="M3 7H7M11 7H21M7 5H11V9H7ZM3 17H13M17 17H21M13 15H17V19H13Z" />
    </svg>
  );
}

export function BrandMark() {
  return (
    <svg aria-hidden="true" viewBox="0 0 46 40" fill="currentColor" fillRule="evenodd">
      <path d="M23 3.5 36 11 39 9.27 43.47 3.5H46L40.33 10.81 37 12.74V28.42L23 36.5 9 28.42V12.74L5.67 10.81 0 3.5H2.53L7 9.27 10 11Z M23 5.81 11 12.73V27.27L23 34.19 35 27.27V12.73Z M16 13H18V19H28V13H30V27H28V21H18V27H16Z" />
    </svg>
  );
}

export { Back } from "./Back";
export { LanguageMenu } from "./LanguageMenu";
export { Select, type SelectOption, type SelectProps } from "./Select";
export { Checkbox } from "./Checkbox";
export { Tabs } from "./Tabs";
export { Markdown } from "./Markdown";
export { Files, byteSize, clock, fileRefused, kindOf } from "./Files";
export { Modal } from "./Modal";
export { default as messengerStyles } from "./messenger.module.css";
export { ConfirmInline, ConfirmWindow } from "./Confirm";
export { CopyButton } from "./CopyButton";
export { Count } from "./Count";
export { Portrait } from "./Portrait";
export { SearchField } from "./SearchField";
export { MessengerCard, MessengerPanel, messengerError, messengerWords, useMessengerOverview, type Connector } from "./Messenger";

/**
 * One row of an agent's card (schedule, inbox, work instructions): a framed section whose header button
 * opens and closes it; icon and title on the left, an optional badge and the arrow on the right.
 */
export function ToolRow({
  title,
  icon,
  badge,
  open,
  onToggle,
  children,
}: {
  title: string;
  icon: ReactNode;
  badge?: string;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <CutFrame as="section" className={styles.toolRow}>
      <Button type="button" variant="ghost" className={styles.toolToggle} aria-expanded={open} onClick={onToggle}>
        <span className={styles.toolHeading}>
          {icon}
          <span>{title}</span>
        </span>
        <span className={styles.toolMeta}>
          {badge && <Badge>{badge}</Badge>}
          {open ? <ChevronDown size={15} aria-hidden /> : <ChevronRight size={15} aria-hidden />}
        </span>
      </Button>
      {open && <div className={styles.toolBody}>{children}</div>}
    </CutFrame>
  );
}
