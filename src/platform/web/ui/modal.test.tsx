import { expect, it, vi } from "vitest";
import type { ReactElement } from "react";
import { Modal } from "./Modal";

// No DOM here: the window's own element is taken as rendered and its key handler is pressed.
const effects = vi.hoisted(() => ({ current: null as (() => void | (() => void))[] | null }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useRef: (current: unknown) => ({ current }),
  useLayoutEffect: (effect: () => void | (() => void)) => {
    effects.current?.push(effect);
  },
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

it("Escape on document.body reaches only the topmost open modal, then the one below after it closes", () => {
  const body = {};
  const listeners: ((event: object) => void)[] = [];
  vi.stubGlobal("document", {
    body,
    addEventListener: (type: string, listener: (event: object) => void) => {
      if (type === "keydown") listeners.push(listener);
    },
    removeEventListener: (type: string, listener: (event: object) => void) => {
      const i = listeners.indexOf(listener);
      if (type === "keydown" && i >= 0) listeners.splice(i, 1);
    },
  });
  effects.current = [];
  const cleanups: (() => void)[] = [];
  const mount = (onClose: () => void) => {
    const { props } = Modal({ onClose }) as ReactElement<{ ref: { current: unknown } }>;
    props.ref.current = { showModal: vi.fn(), close: vi.fn() };
    const cleanup = effects.current!.pop()!() as () => void;
    cleanups.push(cleanup);
    return () => {
      const i = cleanups.indexOf(cleanup);
      if (i >= 0) {
        cleanups.splice(i, 1);
        cleanup();
      }
    };
  };
  const escapeOnBody = () => {
    const event = {
      key: "Escape",
      target: body,
      defaultPrevented: false,
      preventDefault() {
        this.defaultPrevented = true;
      },
      stopPropagation() {},
    };
    for (const listener of listeners.slice()) listener(event);
    return event;
  };
  try {
    const bottomClose = vi.fn();
    const topClose = vi.fn();
    const unmountBottom = mount(bottomClose);
    const unmountTop = mount(topClose);

    // Top modal receives Escape on document.body even if it ignores close (as while busy).
    const first = escapeOnBody();
    expect(first.defaultPrevented).toBe(true);
    expect(topClose).toHaveBeenCalledTimes(1);
    expect(bottomClose).not.toHaveBeenCalled();

    const second = escapeOnBody();
    expect(second.defaultPrevented).toBe(true);
    expect(topClose).toHaveBeenCalledTimes(2);
    expect(bottomClose).not.toHaveBeenCalled();

    unmountTop();

    const afterTop = escapeOnBody();
    expect(afterTop.defaultPrevented).toBe(true);
    expect(bottomClose).toHaveBeenCalledTimes(1);

    unmountBottom();
    expect(listeners).toHaveLength(0);
  } finally {
    while (cleanups.length) cleanups.pop()!();
    effects.current = null;
    vi.unstubAllGlobals();
  }
});
