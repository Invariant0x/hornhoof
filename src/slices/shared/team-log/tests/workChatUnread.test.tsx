import { expect, test, vi } from "vitest";
import type { WorkChatProps } from "../ui/web";
import type { Messages } from "../ui/web/workChatState";
import { workChatHtml as html, workChatProps } from "./workChatRender";

const props = (over: Partial<WorkChatProps> = {}) =>
  workChatProps({ loadConversation: vi.fn(async (): Promise<Messages> => [{ who: "mira", body: "Hi", id: "l1" }]), ...over });

const crew = {
  mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" },
  kai: { name: "Kai", role: "Engineer", online: true, subscription: "Codex" },
};
/** The row of each agent in the list, by name. */
const rows = (page: string) =>
  Object.fromEntries(
    [...page.matchAll(/<li[^>]*>(<button.*?<\/button>)<\/li>/g)].map(([, row]) => [row!.match(/<strong>(.*?)<\/strong>/)![1], row!]),
  );

test("the row of the agent carries the number of its unread answers, said in words too", () => {
  const list = rows(html(props({ contacts: crew, unread: { kai: 2 } }), "ru"));
  expect(list.Kai).toContain('aria-description="2 непрочитанных"');
  expect(list.Kai).toMatch(/data-count="" class="[^"]*">2<\/b>/);
  expect(list.Mira).not.toMatch(/data-count|aria-description/);
});

test("with nothing unread, or no summary yet, no row carries a mark and no line stands above the list", () => {
  for (const unread of [{}, undefined]) expect(html(props({ contacts: crew, unread }))).not.toMatch(/data-count|unread message/);
  expect(html(props({ contacts: crew, unread: { kai: 2 } }))).not.toContain('role="status">2');
});

test("rendering a dialog, without it being seen, reads nothing", () => {
  const onReadConversation = vi.fn();
  html(props({ onReadConversation }));
  expect(onReadConversation).not.toHaveBeenCalled();
});
