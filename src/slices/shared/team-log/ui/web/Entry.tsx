import { useImperativeHandle, useLayoutEffect, useRef, type ComponentPropsWithRef, type ReactNode } from "react";

type Measured = Pick<HTMLTextAreaElement, "offsetHeight" | "clientHeight" | "scrollHeight"> & {
  style: Pick<CSSStyleDeclaration, "height" | "marginBottom">;
};

/** Makes the field as high as its text. Where it stops and scrolls is the `max-height` of the place's style. */
export function fit(field: Measured) {
  // The margin holds its place while it is one line high: the log above must not lose its scroll.
  field.style.marginBottom = `${field.offsetHeight}px`;
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight + field.offsetHeight - field.clientHeight}px`;
  field.style.marginBottom = "";
}

/** The line a message is written in, of the talk and of the meeting: Enter sends, Shift+Enter breaks the line, and
 *  the voice stands in the button's place while there is nothing written. The frame is the place's (`className`). */
export function Entry({ className, children, send, button, voice, ref, ...field }: ComponentPropsWithRef<"textarea"> & {
  className?: string;
  send: () => void;
  button: ReactNode;
  voice?: ReactNode;
}) {
  const own = useRef<HTMLTextAreaElement>(null);
  useImperativeHandle(ref, () => own.current!, []);
  // Typed, sent or put in by the page; and a narrower or wider field wraps its text anew.
  useLayoutEffect(() => fit(own.current!), [field.value]);
  useLayoutEffect(() => {
    const el = own.current!;
    let width = el.offsetWidth;
    const watch = new ResizeObserver(() => {
      if (el.offsetWidth === width) return;
      width = el.offsetWidth;
      fit(el);
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return (
    <div className={className}>
      {children}
      <textarea
        ref={own}
        rows={1}
        aria-label={field.placeholder}
        {...field}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
          e.preventDefault();
          send();
        }}
      />
      {voice || button}
    </div>
  );
}
