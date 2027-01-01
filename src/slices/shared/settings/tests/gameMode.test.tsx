import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { expect, test, vi } from "vitest";
import { GameMode } from "../ui/web/gameMode";

type Pressed = { onClick: () => void };
type Asked = { title: string; onConfirm: () => void; onCancel: () => void };
const shown: { switch?: Pressed; window?: Asked } = {};
// The controls draw nothing here, so React needs no DOM: only what they were given is looked at.
vi.mock("#controls", () => ({
  Switch: (props: Pressed & { children: ReactNode }) => ((shown.switch = props), null),
  ConfirmWindow: (props: Asked) => ((shown.window = props), null),
}));

test("the game mode is written only after the window is confirmed", async () => {
  vi.stubGlobal("window", { HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const document = { nodeType: 9, addEventListener() {} };
  const root = createRoot({ nodeType: 1, nodeName: "DIV", tagName: "DIV", namespaceURI: "http://www.w3.org/1999/xhtml",
    ownerDocument: document, addEventListener() {} } as unknown as Element);
  const save = vi.fn(async () => {});
  await act(async () => root.render(<GameMode on busy={false} onChange={save} />));
  await act(async () => shown.switch!.onClick());
  expect(shown.window!.title).toBe("Turn game mode off?");
  await act(async () => shown.window!.onCancel());
  expect(save).not.toHaveBeenCalled();
  await act(async () => shown.switch!.onClick());
  await act(async () => shown.window!.onConfirm());
  expect(save).toHaveBeenCalledExactlyOnceWith(false);
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});
