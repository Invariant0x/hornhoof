import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { tr } from "../../ui/web/bridge/labels";
import type { Contact, Transcript } from "../../ui/web/bridge/communications";
import { Dialog } from "../../ui/web/bridge/Dialog";
import { availablePreview, latestReply, readThrough, unreadCount, visibleHistory } from "../../ui/web/bridge/radioPreview";
import { BridgeControls } from "../../ui/web/bridge/BridgeControls";

const lara: Contact = {
  name: "Lara", role: "Coordinator", kind: "agent", online: true, room: "Cabin",
  status: "Taking a break", task: "Internal task", subscription: "Service",
};

const ask = (body: string, id?: string, at?: number): Transcript[number] => ({ who: "mira", id, body, at });
const answer = (body: string): Transcript[number] => ({ who: "me", body });

describe("Bridge message card", () => {
  test("passes one entire incoming reply through unchanged, regardless of punctuation or language", () => {
    for (const text of ["Привет! Куда отправимся? Какая у нас цель?", "First? No, this one.", "Tudo certo.\nQual versão?", "⛵".repeat(400)]) {
      expect(latestReply([ask("Earlier question?"), ask(text)])).toEqual(text);
    }
    expect(latestReply([])).toBe("");
  });

  test("a reply, including a held message, retires previous questions", () => {
    expect(latestReply([ask("Why?"), answer("Because.")])).toBe("");
    expect(latestReply([ask("Why?"), answer("Because."), ask("OK")])).toBe("OK");
    expect(latestReply([ask("Why?"), answer("What?")])).toBe("");
  });

  test("only a specific incoming message with a real delivery id may be acknowledged", () => {
    expect(readThrough([ask("Hello?"), answer("yes")])).toBeUndefined();
    expect(readThrough([ask("Why?", "5", 5), { ...answer("Ok"), id: "6" }])).toBe(5);
    expect(readThrough([ask("Old", "6", 6), ask("New", "7", 7)])).toBe(7);
    expect(visibleHistory(Array.from({ length: 64 }, (_, i) => ask(String(i), "m" + i)))[0]?.id).toBe("m4");
    expect(unreadCount(0)).toBe(0);
    expect(unreadCount(-1)).toBe(0);
    expect(unreadCount(12)).toBe(12);
    expect(unreadCount(Infinity)).toBe(0);
  });

  test("unknown, excluded or human contacts cannot issue messages on the bridge", () => {
    const row = { agentId: "a", id: "m1", body: "Question?", unread: true };
    expect(availablePreview(row, { a: lara })).toEqual(row);
    expect(availablePreview(row, { a: { ...lara, kind: "human" } })).toBeUndefined();
    expect(availablePreview(row, {})).toBeUndefined();
    expect(availablePreview({ ...row, agentId: "constructor" }, {})).toBeUndefined();
    expect(availablePreview({ ...row, body: " " }, { a: lara })).toBeUndefined();
  });

  test("a single reply target and a separate hide action replace the cabin, job and activity", () => {
    const mark = vi.fn();
    const base = {
      person: lara, messages: [ask("Hello! Ready?", "m1")], notice: "", greeting: true, floating: false,
      portrait: "", change: vi.fn(), add: vi.fn(), reply: async () => ({ id: "l", at: 1 }), onRead: mark,
    };
    const card = renderToStaticMarkup(createElement(Dialog, { ...base, mode: "note" }));
    expect(card).toContain('aria-label="' + tr("Ответить") + ' · Lara"');
    expect(card).toContain('aria-label="' + tr("Скрыть сообщение") + '"');
    expect(card).toContain(">Hello! Ready?</p>");
    expect(card.split("Hello! Ready?")).toHaveLength(2);
    expect(card).not.toContain('data-signal="true"');
    const fresh = renderToStaticMarkup(createElement(Dialog, { ...base, mode: "note", signal: true }));
    expect(fresh).toContain('data-signal="true"');
    expect(fresh.split("Hello! Ready?")).toHaveLength(2);
    for (const text of ["Taking a break", "Internal task", "Cabin", "Coordinator"]) expect(card).not.toContain(text);
    expect(mark).not.toHaveBeenCalled();
    const thread = renderToStaticMarkup(createElement(Dialog, { ...base, mode: "chat" }));
    for (const text of ["Taking a break", "Internal task", "Coordinator", "Hello! Ready?"]) expect(thread).toContain(text);
    expect(thread).toContain(tr("Свернуть чат"));
    expect(thread).not.toContain(tr("Ответить") + " · Lara");
  });
});

test("lower console keeps its ship actions, three views, center and zoom without another caption", () => {
  const html = renderToStaticMarkup(createElement(BridgeControls, {
    zoom: 1, preset: "iso", pinRoof: true, yardOpen: false, busy: false, selecting: false,
    openYard: vi.fn(), openMap: vi.fn(), changeZoom: vi.fn(), toggleRoof: vi.fn(), select: vi.fn(),
  }));
  for (const name of ["Верфь", "Карта команды", "Камера", "Изометрия", "Вид сзади", "Держать крышу открытой",
    "Приблизить", "Отдалить", "Отцентровать и вернуть масштаб 100%"] as const) {
    expect(html).toContain('aria-label="' + tr(name) + '"');
  }
  expect(html).not.toContain(">" + tr("Верфь") + "<");
  expect(html).not.toContain('aria-haspopup="dialog"');
});
