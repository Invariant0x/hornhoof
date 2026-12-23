import { expect, test, vi } from "vitest";
import type { WorkChatProps } from "../ui/web";
import type { Messages } from "../ui/web/workChatState";
import { workChatHtml as html, workChatProps } from "./workChatRender";

const props = (over: Partial<WorkChatProps> = {}) =>
  workChatProps({ loadConversation: vi.fn(async (): Promise<Messages> => [{ who: "mira", body: "Hi", id: "l1" }]), ...over });

test("Communications shows the one unread count the host gives, in the interface language", () => {
  expect(html(props({ unread: 3 }))).toContain("3 unread messages");
  expect(html(props({ unread: 1 }), "ru")).toContain("1 непрочитанное");
  expect(html(props({ unread: 5 }), "ru")).toContain("5 непрочитанных");
  expect(html(props({ unread: 2 }), "pt-BR")).toContain("2 mensagens não lidas");
});

test("no count is shown when nothing is unread or the host gives no summary", () => {
  for (const unread of [0, undefined]) expect(html(props({ unread }))).not.toMatch(/unread message/);
});

test("rendering a dialog, without it being seen, reads nothing", () => {
  const onReadConversation = vi.fn();
  html(props({ onReadConversation }));
  expect(onReadConversation).not.toHaveBeenCalled();
});
