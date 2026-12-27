import { expect, it, vi } from "vitest";
import type { ReactElement } from "react";
import { Modal } from "./Modal";

// No DOM here: the window's own element is taken as rendered and its key handler is pressed.
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useRef: (current: unknown) => ({ current }),
  useLayoutEffect: () => {},
}));

it("a selection drawn out of the window does not close it, a press outside does", () => {
  const onClose = vi.fn();
  type Props = { ref: { current: unknown } } & Record<"onPointerDown" | "onClick", (event: object) => void>;
  const { props } = Modal({ onClose }) as ReactElement<Props>;
  const dialog = (props.ref.current = {});
  props.onPointerDown({ target: {} });
  props.onClick({ target: dialog });
  expect(onClose).not.toHaveBeenCalled();
  props.onPointerDown({ target: dialog });
  props.onClick({ target: dialog });
  expect(onClose).toHaveBeenCalledTimes(1);
});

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
