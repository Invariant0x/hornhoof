// What the host does not give, the chat does not offer: one who may neither open a terminal nor connect an agent
// sees no button for it.
import { expect, test } from "vitest";
import { workChatHtml, workChatProps } from "./workChatRender";

const open = { selected: { kind: "direct" as const, id: "mira" } };

test("the terminal and the connection of an agent are offered only to who the host lets", () => {
  const captain = workChatHtml(workChatProps(open));
  expect(captain).toContain('aria-label="Terminal"');
  expect(captain).toContain("Connect an agent");
  const member = workChatHtml(workChatProps({ ...open, onTerminal: undefined, onConnect: undefined }));
  expect(member).not.toContain('aria-label="Terminal"');
  expect(member).not.toContain("Connect an agent");
});
