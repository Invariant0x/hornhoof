import { expect, test, vi } from "vitest";
import type { Connector } from "../ui/web";
import { workChatHtml as html, workChatProps as props } from "./workChatRender";

const Logo = () => <svg data-logo="tg" />;
const telegram: Connector = { id: "telegram", label: "Telegram", Logo, state: "linked", open: vi.fn() };
const slack: Connector = { id: "slack", label: "Slack", Logo, state: "error", open: vi.fn() };

test("the section is called Communications in every language; only the label changed", () => {
  expect(html(props())).toContain('aria-label="Communications"');
  expect(html(props(), "ru")).toContain('aria-label="Центр связи"');
  expect(html(props(), "pt-BR")).toContain('aria-label="Comunicações"');
  for (const old of ["Work chat", "Рабочий чат", "Chat de trabalho"]) expect(html(props(), "ru") + html(props())).not.toContain(old);
});

test("without working integrations there is no service button at all", () => {
  for (const connectors of [undefined, []]) {
    const out = html(props({ connectors }));
    expect(out).not.toContain("Messaging services");
    expect(out).not.toContain("data-service");
  }
});

test("each working service has its own button with its logo, name and state, and nothing opens by itself", () => {
  const out = html(props({ connectors: [telegram, slack] }), "ru");
  expect(out).toContain('aria-label="Сервисы связи"');
  expect(out).toMatch(/data-service="telegram" data-state="linked" aria-label="Telegram · подключён"/);
  expect(out).toMatch(/data-service="slack" data-state="error" aria-label="Slack · ошибка"/);
  expect(out.match(/data-logo="tg"/g)).toHaveLength(2);
  expect(telegram.open).not.toHaveBeenCalled();
  expect(slack.open).not.toHaveBeenCalled();
});

test("the member settings button of the big chat is the same sliders icon as the quick chat's, from #controls", () => {
  const out = html(props());
  const button = /<button[^>]*aria-label="Profile"[^>]*>([\s\S]*?)<\/button>/.exec(out)?.[1] ?? "";
  expect(button).toContain('d="M3 7H7M11 7H21M7 5H11V9H7ZM3 17H13M17 17H21M13 15H17V19H13Z"');
  expect(out).not.toContain("lucide-user-round");
});
