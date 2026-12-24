import { expect, it, vi } from "vitest";
import type { ReactElement } from "react";
import { Modal } from "./Modal";

// No DOM here: the window's own element is taken as rendered and its key handler is pressed.
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useRef: (current: unknown) => ({ current }),
  useLayoutEffect: () => {},
}));

it("Escape pressed in a window is spent there: a screen under it that listens too never gets it", () => {
  const onClose = vi.fn();
  const screen = vi.fn();
  const window = Modal({ onClose }) as ReactElement<{ onKeyDown: (event: object) => void }>;
  const press = (key: string) => {
    let stopped = false;
    const event = { key, defaultPrevented: false, preventDefault: () => {}, stopPropagation: () => (stopped = true) };
    window.props.onKeyDown(event);
    if (!stopped) screen(key);
  };
  press("Escape");
  press("a");
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(screen.mock.calls).toEqual([["a"]]);
});
