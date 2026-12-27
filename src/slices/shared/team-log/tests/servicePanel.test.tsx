// A messaging service's panel opens inside the chat, in the conversation's place: a plain way back to the
// conversations on top, the same conversation and its draft afterwards, and on a narrow screen it takes the
// conversation's pane and leads back to that conversation.
import { isValidElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import { Right, ServicePanel } from "../ui/web/WorkChat";
import { hostPorts } from "../ui/web/workChatPorts";
import { afterService, ChatStore, shownPane } from "../ui/web/workChatState";
import { workChatHtml, workChatProps } from "./workChatRender";

const panel = <div data-panel="telegram">Telegram settings</div>;
const flush = () => new Promise((r) => setTimeout(r, 0));

test("the panel stands in the conversation's place with a way back on top, in every language", () => {
  const words: [Language, string][] = [
    ["en", "Back to chats"],
    ["ru", "К диалогам"],
    ["pt-BR", "Voltar às conversas"],
  ];
  for (const [language, word] of words) {
    const out = workChatHtml(workChatProps({ servicePanel: panel, onServiceBack: vi.fn() }), language);
    expect(out).toContain('data-panel="telegram"');
    expect(out).toMatch(new RegExp(">" + word + "</span></button>[\\s\\S]*data-panel"));
    expect(out).not.toContain("<textarea");
    // One chat: the list stays beside it, nothing opens below or apart.
    expect(out.match(/data-panel/g)).toHaveLength(1);
    expect(out).toMatch(/data-focus="list"[\s\S]*data-panel/);
  }
  const without = workChatHtml(workChatProps());
  expect(without).not.toContain("data-panel");
  expect(without).toContain("<textarea");
});

test("the way back calls onServiceBack", () => {
  const onBack = vi.fn();
  const shown = ServicePanel({ label: "Back to chats", panel, onBack });
  const kids: unknown[] = isValidElement<{ children?: unknown }>(shown) ? [shown.props.children].flat() : [];
  const button = kids.find((child): child is ReactElement<{ onClick: () => void }> =>
    isValidElement<{ onClick?: unknown }>(child) && typeof child.props.onClick === "function",
  );
  button?.props.onClick();
  expect(onBack).toHaveBeenCalledTimes(1);
});

test("the host's meeting stays under the panel, hidden", () => {
  const out = workChatHtml(workChatProps({ meeting: <p>meeting</p>, servicePanel: panel, onServiceBack: vi.fn() }));
  expect(out).toMatch(/hidden=""[^>]*><p>meeting<\/p>/);
  expect(out).toContain('data-panel="telegram"');
});

test("after the panel the same conversation is open with the same draft", async () => {
  const p = workChatProps({ onServiceBack: vi.fn() });
  const store = new ChatStore(hostPorts(() => p));
  store.open("direct:mira");
  await flush();
  store.draft("direct:mira", "Half a sentence");
  const right = (servicePanel?: typeof panel) =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Right p={{ ...p, servicePanel }} open={{ kind: "direct", id: "mira" }} store={store} onBack={vi.fn()} onServiceBack={vi.fn()} />
      </LocaleProvider>,
    );
  expect(right(panel)).not.toContain("Half a sentence");
  const back = right();
  expect(back).toMatch(/<textarea[^>]*>Half a sentence<\/textarea>/);
  expect(back).toContain("Mira");
  expect(store.thread("direct:mira").draft).toBe("Half a sentence");
});

test("on a narrow screen the panel takes the conversation's pane and leads back to the conversation", () => {
  expect(shownPane("list", true)).toBe("dialog");
  expect(shownPane("list", false)).toBe("list");
  expect(shownPane("dialog", false)).toBe("dialog");
  // Back from the panel: the conversation that is open, not the list; the list only when none is.
  expect(afterService("list", true)).toBe("dialog");
  expect(afterService("list", false)).toBe("list");
  const out = workChatHtml(workChatProps({ servicePanel: panel, onServiceBack: vi.fn() }));
  expect(out).toMatch(/<section [^>]*data-pane="dialog"/);
});
