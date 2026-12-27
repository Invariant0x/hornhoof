// Server-rendered markup cannot be clicked. A test that mocks "#controls" with `withClickable` keeps every
// Button that was rendered, so it can press one by its label and see what the component then calls.
import { createElement, type ComponentProps, type ReactNode } from "react";
import type { Loading as RealLoading } from "#controls";

type Shown = { "aria-label"?: string; disabled?: boolean; onClick?: (e: { detail: number }) => void; children?: ReactNode };
const shown: Shown[] = [];

export function withClickable<T extends { Loading: typeof RealLoading }>(real: T): T {
  const Button = (p: Shown) => {
    shown.push(p);
    return createElement("button", { "aria-label": p["aria-label"], disabled: p.disabled }, p.children);
  };
  // The button "Loading" draws itself is kept too, as "retry".
  const Loading = (p: ComponentProps<typeof RealLoading>) => {
    if (p.error && p.onRetry) shown.push({ "aria-label": "retry", onClick: p.onRetry });
    return createElement(real.Loading, p);
  };
  return { ...real, Button, Loading };
}

export const forgetButtons = () => void (shown.length = 0);
export const buttonLabels = () => shown.map((b) => b["aria-label"]);

export function press(label: string) {
  const button = [...shown].reverse().find((b) => b["aria-label"] === label);
  if (!button?.onClick) throw new Error("no button \"" + label + "\" was shown");
  // As a screen reader or a script presses: a click with no pointer behind it.
  button.onClick({ detail: 0 });
}
