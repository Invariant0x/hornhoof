// The services' buttons above the conversations: the slice's own mark, the short name from the id as the visible
// text, the slice's localized label as the action, and setup only for the owner.
import type { SVGProps } from "react";
import { expect, test, vi } from "vitest";
import type { Language } from "#locale";
import type { Connector } from "#controls";
import { workChatHtml as html, workChatProps as props } from "./workChatRender";

const logo = (testid: string) => (svg: SVGProps<SVGSVGElement>) => <svg data-testid={testid} aria-hidden={svg["aria-hidden"]} focusable={svg.focusable} />;
const service = (id: Connector["id"], state: Connector["state"], label: string): Connector => ({ id, label, Logo: logo(id + "-logo"), state, open: vi.fn() });
const button = (out: string, id: string) => new RegExp('<button[^>]*data-service="' + id + '"[^>]*>([\\s\\S]*?)</button>').exec(out);
const visible = (inner = "") => inner.replace(/<[^>]+>/g, "");

test("the button draws the mark the service gave, hidden from the screen reader", () => {
  const out = html(props({ connectors: [service("telegram", "setup", "Connect Telegram"), service("slack", "linked", "Slack")] }));
  expect(button(out, "telegram")?.[1]).toMatch(/<svg data-testid="telegram-logo" aria-hidden="true" focusable="false"><\/svg>/);
  expect(button(out, "slack")?.[1]).toMatch(/<svg data-testid="slack-logo" aria-hidden="true" focusable="false"><\/svg>/);
});

test("the visible text is the short name from the id, whatever the state, the label and the language", () => {
  for (const language of ["en", "ru", "pt-BR"] satisfies Language[]) {
    for (const state of ["setup", "ready", "linked", "error"] satisfies Connector["state"][]) {
      const out = html(props({ connectors: [service("telegram", state, "Подключить Telegram"), service("slack", state, "Connect Slack")] }), language);
      expect(visible(button(out, "telegram")?.[1])).toBe("Telegram");
      expect(visible(button(out, "slack")?.[1])).toBe("Slack");
    }
  }
});

test("on setup the label and the title are exactly the label the service gave", () => {
  const out = html(props({ connectors: [service("telegram", "setup", "Подключить Telegram"), service("slack", "setup", "Conectar Slack")] }), "ru");
  expect(button(out, "telegram")?.[0]).toContain('aria-label="Подключить Telegram" title="Подключить Telegram"');
  expect(button(out, "slack")?.[0]).toContain('aria-label="Conectar Slack" title="Conectar Slack"');
});

test("in the other states the label is the service's label with the state", () => {
  const words: [Language, Connector["state"], string][] = [
    ["en", "linked", "Slack · connected"],
    ["ru", "ready", "Slack · подключить"],
    ["pt-BR", "error", "Slack · erro"],
  ];
  for (const [language, state, label] of words) {
    const out = html(props({ connectors: [service("slack", state, "Slack")] }), language);
    expect(button(out, "slack")?.[0]).toContain('aria-label="' + label + '" title="' + label + '"');
  }
});

test("someone who is not the owner sees no setup: the slices give them only working services", () => {
  // For a non-owner a service that does not work yet is no connector at all (telegram/slack connectorFor).
  for (const connectors of [[], [service("slack", "linked", "Slack")]]) {
    const out = html(props({ connectors }), "ru");
    expect(out).not.toContain('data-state="setup"');
    expect(out).not.toMatch(/aria-label="Подключить (Telegram|Slack)"/);
  }
});
