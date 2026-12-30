import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { WorldlessNav } from "./shell";

// READ (F08/F54): one summary of unread lines for every screen; the host keeps the line IDs it shows and marks a
// conversation read only through what WorkChat and the Bridge report; the latest line is the chat's own text.
describe("READ host: one summary for every screen", () => {
  it("the worldless tabs show the unread count of the one summary", () => {
    const tabs = (unread?: number) =>
      renderToStaticMarkup(createElement(WorldlessNav, { page: "tasks", go: () => undefined, unread, labels: { chat: "Центр связи", tasks: "Задачи", crew: "Команда", settings: "Настройки" } }));
    expect(tabs(3)).toContain("Центр связи<span data-unread=\"\"> · 3</span>");
    expect(tabs(0)).not.toContain("data-unread");
    expect(tabs()).not.toContain("data-unread");
  });

});
