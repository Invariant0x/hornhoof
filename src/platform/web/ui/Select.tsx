import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown } from "lucide-react";
import { computePlacement, edgeEnabled, initialActive, matchTypeahead, stepEnabled, type SelectOption } from "./selectLogic";
import styles from "./select.module.css";

export type { SelectOption };

export type SelectProps = {
  value: string;
  onChange: (value: string) => void;
  options: readonly SelectOption[];
  "aria-label": string;
  disabled?: boolean;
  className?: string;
  id?: string;
  /** The field of a form read by name. */
  name?: string;
  "aria-invalid"?: boolean;
};

export type SelectControlProps = SelectProps & {
  variant?: "field" | "language";
  leading?: ReactNode;
  triggerAriaLabel?: string;
  optionLang?: (value: string) => string | undefined;
  wrapperClassName?: string;
};

const isPrintable = (e: KeyboardEvent) => e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey;

function setPopover(el: HTMLDivElement | null, show: boolean) {
  try {
    const opened = Boolean(el?.matches?.(":popover-open"));
    if (show && !opened) el?.showPopover?.();
    if (!show && opened) el?.hidePopover?.();
  } catch {
    return;
  }
}

function guardDialogCancel(dialog: HTMLDialogElement | null) {
  if (!dialog) return;
  const block = (e: Event) => { e.preventDefault(); e.stopPropagation(); };
  dialog.addEventListener("cancel", block, { once: true });
  window.setTimeout(() => dialog.removeEventListener("cancel", block), 0);
}

export function SelectControl(props: SelectControlProps) {
  const { value, onChange, options, "aria-label": ariaLabel, disabled = false, className, id } = props;
  const { variant = "field", leading, triggerAriaLabel, optionLang, wrapperClassName, name } = props;
  const [open, setOpen] = useState(false);
  const [activeIndex, setActiveIndex] = useState(() => initialActive(options, value));
  const listId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const typeahead = useRef<{ query: string; timer?: number }>({ query: "" });

  if (disabled && open) setOpen(false);
  const isOpen = open && !disabled;
  const selectedIndex = options.findIndex((o) => o.value === value);
  const selected = selectedIndex >= 0 ? options[selectedIndex] : undefined;
  const active =
    activeIndex >= 0 && activeIndex < options.length && !options[activeIndex]?.disabled
      ? activeIndex
      : initialActive(options, value);

  const resetTypeahead = () => {
    window.clearTimeout(typeahead.current.timer);
    typeahead.current = { query: "" };
  };
  const pushTypeahead = (char: string) => {
    window.clearTimeout(typeahead.current.timer);
    const query = typeahead.current.query + char;
    typeahead.current = { query, timer: window.setTimeout(resetTypeahead, 500) };
    return query;
  };
  const openMenu = (initial = initialActive(options, value)) => {
    if (disabled) return;
    resetTypeahead();
    setActiveIndex(initial);
    setOpen(true);
  };
  const closeMenu = (returnFocus: boolean) => {
    resetTypeahead();
    setPopover(listRef.current, false);
    setOpen(false);
    if (returnFocus) triggerRef.current?.focus({ preventScroll: true });
  };
  const choose = (next: string) => {
    closeMenu(true);
    if (next !== value) onChange(next);
  };
  const moveActive = (next: number) => {
    if (next < 0) return;
    setActiveIndex(next);
    listRef.current?.children[next]?.scrollIntoView?.({ block: "nearest" });
  };

  useEffect(() => resetTypeahead, []);

  useLayoutEffect(() => {
    const listEl = listRef.current;
    const triggerEl = triggerRef.current;
    if (!isOpen || !listEl || !triggerEl) return;

    setPopover(listEl, true);
    const position = () => {
      const tr = triggerEl.getBoundingClientRect();
      const vv = window.visualViewport;
      const vp = {
        left: vv?.offsetLeft ?? 0,
        top: vv?.offsetTop ?? 0,
        width: vv?.width || document.documentElement.clientWidth || window.innerWidth,
        height: vv?.height || document.documentElement.clientHeight || window.innerHeight,
      };
      const minW = variant === "language" ? Math.max(200, tr.width) : tr.width;
      const capW = Math.max(0, vp.width - 16);
      Object.assign(listEl.style, { maxHeight: "", maxWidth: `${capW}px`, minWidth: `${Math.min(minW, capW)}px` });
      const p = computePlacement(
        tr, vp, listEl.getBoundingClientRect().width,
        listEl.scrollHeight + (listEl.offsetHeight - listEl.clientHeight),
        minW, variant === "language" ? "end" : "start",
      );
      Object.assign(listEl.style, {
        left: `${p.left}px`, top: `${p.top}px`, minWidth: `${p.minWidth}px`,
        maxWidth: `${p.maxWidth}px`, maxHeight: `${p.maxHeight}px`,
      });
      listEl.dataset.placement = p.placement;
    };

    position();
    listEl.querySelector('[data-active="true"]')?.scrollIntoView?.({ block: "center" });
    listEl.focus({ preventScroll: true });

    const onScroll = (e: Event) => e.target !== listEl && position();
    const vv = window.visualViewport;
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", position);
    vv?.addEventListener("resize", position);
    vv?.addEventListener("scroll", position);
    return () => {
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", position);
      vv?.removeEventListener("resize", position);
      vv?.removeEventListener("scroll", position);
      setPopover(listEl, false);
    };
  }, [isOpen, variant, options.length]);

  const onTriggerKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    const openAt =
      event.key === "ArrowDown" ? initialActive(options, value)
      : event.key === "ArrowUp" ? initialActive(options, value, true)
      : event.key === "Home" ? edgeEnabled(options)
      : event.key === "End" ? edgeEnabled(options, true)
      : undefined;
    if (openAt !== undefined) {
      event.preventDefault();
      openMenu(openAt);
    } else if (isPrintable(event) && (event.key !== " " || typeahead.current.query.length > 0)) {
      event.preventDefault();
      const match = matchTypeahead(options, pushTypeahead(event.key), selectedIndex);
      const matched = match >= 0 ? options[match] : undefined;
      if (matched && matched.value !== value) onChange(matched.value);
    }
  };

  const onListKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const stop = () => { event.preventDefault(); event.stopPropagation(); };
    if (event.key === "Tab") return closeMenu(true);
    if (event.key === "Escape" || (event.key === "ArrowUp" && event.altKey)) {
      stop();
      if (event.key === "Escape") guardDialogCancel(triggerRef.current?.closest("dialog") ?? null);
      return closeMenu(true);
    }
    const next =
      event.key === "ArrowDown" ? stepEnabled(options, active, 1)
      : event.key === "ArrowUp" ? stepEnabled(options, active, -1)
      : event.key === "Home" ? edgeEnabled(options)
      : event.key === "End" ? edgeEnabled(options, true)
      : event.key === "PageDown" ? stepEnabled(options, active, 1, 10)
      : event.key === "PageUp" ? stepEnabled(options, active, -1, 10)
      : undefined;
    if (next !== undefined) {
      stop();
      return moveActive(next);
    }
    if (event.key === "Enter" || (event.key === " " && !typeahead.current.query)) {
      stop();
      const chosen = active >= 0 ? options[active] : undefined;
      if (chosen && !chosen.disabled) choose(chosen.value);
    } else if (isPrintable(event)) {
      stop();
      const match = matchTypeahead(options, pushTypeahead(event.key), active);
      if (match >= 0) moveActive(match);
    }
  };

  const portalRoot =
    isOpen && typeof document !== "undefined" ? (triggerRef.current?.closest("dialog") ?? document.body) : null;
  const isLang = variant === "language";
  const triggerClass = isLang ? className : className ? `${styles.trigger} ${className}` : styles.trigger;

  const content = (
    <>
      {name && <input type="hidden" name={name} value={value} />}
      <button
        type="button" id={id} ref={triggerRef} disabled={disabled} className={triggerClass}
        aria-label={triggerAriaLabel ?? ariaLabel} aria-haspopup="listbox" aria-invalid={props["aria-invalid"]}
        aria-controls={isOpen ? listId : undefined} aria-expanded={isOpen}
        popoverTarget={isOpen ? listId : undefined} popoverTargetAction={isOpen ? "hide" : undefined}
        onClick={(event) => {
          // React can mount the popover during this click. Cancel the browser's
          // subsequent popovertarget action so the same click cannot close it.
          event.preventDefault();
          if (isOpen) closeMenu(true);
          else openMenu();
        }}
        onKeyDown={onTriggerKeyDown}
      >
        {leading}
        {isLang ? (selected?.label ?? "") : <span className={styles.label}>{selected?.label ?? ""}</span>}
        <ChevronDown size={isLang ? 14 : 15} className={isLang ? undefined : styles.chevron} aria-hidden="true" />
      </button>
      {portalRoot &&
        createPortal(
          <div
            ref={listRef} id={listId} popover="auto" className={styles.list} data-variant={variant}
            tabIndex={-1} role="listbox" aria-label={ariaLabel}
            aria-activedescendant={active >= 0 ? `${listId}-${active}` : undefined}
            onToggle={(e) => e.newState === "closed" && closeMenu(false)}
            onBlur={(e) => {
              const t = e.relatedTarget as Node | null;
              if (t && !listRef.current?.contains(t) && !triggerRef.current?.contains(t)) closeMenu(false);
            }}
            onKeyDown={onListKeyDown}
          >
            {options.map((option, index) => {
              const isSelected = option.value === value;
              return (
                <div
                  key={`${option.value}-${index}`} id={`${listId}-${index}`} lang={optionLang?.(option.value)}
                  role="option" className={styles.option} aria-selected={isSelected}
                  aria-disabled={option.disabled || undefined} data-active={index === active && !option.disabled}
                  onPointerMove={() => !option.disabled && setActiveIndex(index)}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (!option.disabled) choose(option.value);
                  }}
                >
                  <span className={styles.optionText}>{option.label}</span>
                  {isSelected && <Check size={15} className={styles.check} aria-hidden="true" />}
                </div>
              );
            })}
          </div>,
          portalRoot,
        )}
    </>
  );

  return wrapperClassName ? <div className={wrapperClassName}>{content}</div> : content;
}

export const Select = (props: SelectProps) => <SelectControl {...props} />;
