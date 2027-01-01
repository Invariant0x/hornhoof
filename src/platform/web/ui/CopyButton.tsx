import { useState, type ComponentProps, type MouseEvent } from "react";
import { Check, Copy } from "lucide-react";
import { Button } from "./controls";

type Props = Omit<ComponentProps<typeof Button>, "value" | "onClick" | "children" | "onResult"> & {
  value: string;
  /** The words beside the icon, before and after; without them the icon stands alone and needs an `aria-label`. */
  text?: string;
  done?: string;
  /** `ok` false: the clipboard refused, and the screen offers the way by hand. */
  onResult?: (ok: boolean, button: HTMLButtonElement) => void;
};

/** Puts `value` on the clipboard; the tick stays while `value` is the copied one. */
export function CopyButton({ value, text, done, onResult, ...props }: Props) {
  const [copied, mark] = useState<string>();
  async function copy(event: MouseEvent<HTMLButtonElement>) {
    const button = event.currentTarget;
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      return onResult?.(false, button);
    }
    mark(value);
    onResult?.(true, button);
  }
  const same = copied === value;
  return (
    <Button {...props} onClick={(event) => void copy(event)}>
      {same ? <Check aria-hidden /> : <Copy aria-hidden />}
      {same ? done : text}
    </Button>
  );
}
