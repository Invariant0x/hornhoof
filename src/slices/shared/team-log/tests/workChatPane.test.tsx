// U1-2: a narrow window shows the conversation the address names, right after a reload too, and the
// list when the address names none. The wide list's own pick of a first agent (`selectedId`) never
// switches the narrow screen.
import { expect, test } from "vitest";
import type { WorkChatProps } from "../ui/web";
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
  const p = workChatProps({ groups, selected: { kind: "group", id: "ops" } });
  expect(pane(workChatHtml(p))).toBe("dialog");
});

test("collapsed and opened again, the chat shows what the address names", () => {
  const open = workChatProps({ selected: { kind: "direct", id: "mira" } });
  expect(pane(workChatHtml(open))).toBe("dialog");
  expect(pane(workChatHtml(open))).toBe("dialog");
  expect(pane(workChatHtml(workChatProps({ selected: undefined })))).toBe("list");
});
