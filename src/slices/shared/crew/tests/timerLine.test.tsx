import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import View from "../ui/web/view";

test("a member's card says the nearest time of its timers, and nothing without one", () => {
  const members = ["Lara", "Mira"].map((name) => ({ id: name, name, role: "Analyst", kind: "agent" as const }));
  const html = renderToStaticMarkup(
    <View directory={{ members, machines: [], subscriptions: [] }} onChange={vi.fn()} profiles={{ Lara: { timer: "14:30" } }} />,
  );
  expect(html.match(/14:30/g)).toHaveLength(1);
  expect(html.indexOf("14:30")).toBeGreaterThan(html.indexOf("Lara"));
  expect(html.indexOf("14:30")).toBeLessThan(html.indexOf("Mira"));
});
