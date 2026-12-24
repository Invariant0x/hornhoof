// U1-2: a narrow window shows the conversation the address names, right after a reload too, and the
// list when the address names none. The wide list's own pick of a first agent (`selectedId`) never
// switches the narrow screen.
import { expect, test } from "vitest";
import type { WorkChatProps } from "../ui/web";
import { nextPane, routedPane, type PaneState } from "../ui/web/workChatState";
import { workChatHtml, workChatProps } from "./workChatRender";

const pane = (out: string) => /<section [^>]*data-pane="(list|dialog)"/.exec(out)?.[1];
const groups: NonNullable<WorkChatProps["groups"]> = { ops: { name: "Ops", members: ["mira"] } };

test("a reload on #/chat/<agent> shows the conversation, on #/chat the list", () => {
  expect(pane(workChatHtml(workChatProps({ selected: { kind: "direct", id: "mira" } })))).toBe("dialog");
  // #/chat: the host's first agent for the wide list is only a pick, not an open dialog.
  expect(pane(workChatHtml(workChatProps({ selected: undefined, selectedId: "mira" })))).toBe("list");
  // An address naming nobody in the chat is no open dialog.
  expect(pane(workChatHtml(workChatProps({ selected: { kind: "direct", id: "gone" } })))).toBe("list");
});

test("a reload on a group's address shows the group", () => {
  const p = workChatProps({ groups, onSelectThread: () => undefined, selected: { kind: "group", id: "ops" } });
  expect(pane(workChatHtml(p))).toBe("dialog");
});

test("a meeting the host opens is on the screen of a narrow window, with or without an address", () => {
  expect(pane(workChatHtml(workChatProps({ meeting: <div />, selected: undefined })))).toBe("dialog");
});

test("collapsed and opened again, the chat shows what the address names", () => {
  const open = workChatProps({ selected: { kind: "direct", id: "mira" } });
  expect(pane(workChatHtml(open))).toBe("dialog");
  expect(pane(workChatHtml(open))).toBe("dialog");
  expect(pane(workChatHtml(workChatProps({ selected: undefined })))).toBe("list");
});

test("back and forward follow the address; the person's own moves stand until the address changes", () => {
  let s: PaneState = routedPane(undefined, "direct:mira");
  expect(s.pane).toBe("dialog");
  // Back in the chat: the list, and the host takes the address back to #/chat.
  s = { ...s, pane: nextPane(s.pane, "back") };
  s = routedPane(s, "");
  expect(s.pane).toBe("list");
  // The browser's forward: #/chat/mira again.
  s = routedPane(s, "direct:mira");
  expect(s.pane).toBe("dialog");
  // The browser's back: #/chat.
  s = routedPane(s, "");
  expect(s.pane).toBe("list");
  // Forward to a group.
  s = routedPane(s, "group:ops");
  expect(s.pane).toBe("dialog");
  // A meeting opened over the list stays while the address is the same.
  s = routedPane({ pane: nextPane("list", "meeting"), routed: "" }, "");
  expect(s.pane).toBe("dialog");
});
