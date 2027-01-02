import { useLayoutEffect, useRef, type ComponentProps, type KeyboardEvent as ReactKeyboardEvent } from "react";

type Props = Omit<ComponentProps<"dialog">, "ref" | "onClose"> & { onClose: () => void };

const open: HTMLDialogElement[] = [];

/** A modal window's behaviour, without any look: it opens over the page, asks to be closed by Escape or a
 * press outside, stays open while `onClose` does nothing, and gives the focus back to what opened it. */
export function Modal({ onClose, ...rest }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  // A selection drawn from inside to outside ends in a click on the window: only a press begun there closes it.
  const outside = useRef(false);
  // A prevented Escape never reaches the browser's own close, which a second press could not be refused.
  const escape = (event: KeyboardEvent | ReactKeyboardEvent) => {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    event.stopPropagation();
    close.current();
  };
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    open.push(dialog);
    // The focus falls to the body when every button is disabled: that Escape is heard on the document.
    const key = (event: KeyboardEvent) => {
      if (event.target === document.body && open.at(-1) === dialog) escape(event);
    };
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("keydown", key);
      const i = open.lastIndexOf(dialog);
      if (i >= 0) open.splice(i, 1);
      dialog.close();
    };
  }, []);
  return (
    <dialog
      {...rest}
      ref={ref}
      // On the window itself, so that a screen under it, which holds it in React's tree, is not asked first.
      onKeyDown={escape}
      onCancel={(event) => {
        event.preventDefault();
        event.stopPropagation();
        close.current();
      }}
      onPointerDown={(event) => {
        outside.current = event.target === ref.current;
      }}
      onClick={(event) => {
        if (outside.current && event.target === ref.current) close.current();
        outside.current = false;
      }}
    />
  );
}
