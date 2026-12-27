import type { ComponentPropsWithRef, ReactNode } from "react";

/** The line a message is written in, of the talk and of the meeting: Enter sends, Shift+Enter breaks the line, and
 *  the voice stands in the button's place while there is nothing written. The frame is the place's (`className`). */
export function Entry({ className, children, send, button, voice, ...field }: ComponentPropsWithRef<"textarea"> & {
  className?: string;
  send: () => void;
  button: ReactNode;
  voice?: ReactNode;
}) {
  return (
    <div className={className}>
      {children}
      <textarea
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
