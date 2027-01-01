// The browser's Back or Forward swaps the narrow window's pane through the address alone: focus follows it too.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, test, vi } from "vitest";
import { WorkChat } from "../ui/web";
import { focusShown } from "../ui/web/paneFocus";
import { workChatProps } from "./workChatRender";

// Only the chat's own two boxes are drawn, so React needs no more of a DOM than this.
vi.mock("../ui/web/WorkChatList", () => ({ ContactList: () => null }));
vi.mock("../ui/web/WorkChatDialog", () => ({ Dialog: () => null }));
vi.mock("../ui/web/paneFocus", () => ({ focusShown: vi.fn() }));

test("a pane swapped by the address moves the focus, and the first one shown does not", async () => {
  vi.stubGlobal("window", { HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const element = (name: string): object => ({
    nodeType: 1, nodeName: name.toUpperCase(), tagName: name.toUpperCase(), style: {},
    namespaceURI: "http://www.w3.org/1999/xhtml", ownerDocument: document,
    appendChild() {}, insertBefore() {}, removeChild() {}, setAttribute() {}, removeAttribute() {}, addEventListener() {},
  });
  const document = { nodeType: 9, addEventListener() {}, createElement: element };
  const root = createRoot(element("div") as Element);
  const open = workChatProps({ selected: { kind: "direct", id: "mira" } });
  await act(async () => root.render(<WorkChat {...open} />));
  expect(focusShown).not.toHaveBeenCalled();
  await act(async () => root.render(<WorkChat {...open} selected={undefined} />));
  expect(focusShown).toHaveBeenLastCalledWith(expect.anything(), "list");
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});
