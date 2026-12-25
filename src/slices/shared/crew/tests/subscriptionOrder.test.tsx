import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Connection, Directory } from "@contract";
import { ordered, press, type Order } from "../ui/web/subscriptionOrder";
import css from "../ui/web/roster.module.css";
import View from "../ui/web/view";

const sub = (name: string, machineId?: string, limits?: Connection["limits"]): Connection =>
  ({ id: name, name, provider: "Claude", ownerId: "cap", enabled: true, machineId, limits });
const directory: Directory = {
  members: [],
  machines: [{ id: "1", name: "Air", platform: "macOS", online: true }, { id: "2", name: "Mini", platform: "macOS", online: true }],
  subscriptions: [
    sub("Delta", "2", { window: 10, week: 90 }),
    sub("Bravo", undefined, { window: 50 }),
    sub("Charlie", "1"),
    sub("Alpha", "2", { used: 20 }),
  ],
};
const names = (key: Order["key"], down: boolean) =>
  ordered(directory, directory.subscriptions, { key, down }, "en").map((s) => s.name).join(" ");

test("by name, both ways", () => {
  expect(names("name", false)).toBe("Alpha Bravo Charlie Delta");
  expect(names("name", true)).toBe("Delta Charlie Bravo Alpha");
});

test("by machine: its name, equal ones by name, without a machine last both ways", () => {
  expect(names("machine", false)).toBe("Charlie Alpha Delta Bravo");
  expect(names("machine", true)).toBe("Alpha Delta Charlie Bravo");
});

test("by limit: the tightest window shown, unknown last both ways", () => {
  expect(names("limit", true)).toBe("Delta Bravo Alpha Charlie");
  expect(names("limit", false)).toBe("Alpha Bravo Delta Charlie");
});

test("a second press turns the order round; the limit opens with the most used first", () => {
  expect(press(undefined, "name")).toEqual({ key: "name", down: false });
  expect(press({ key: "name", down: false }, "name")).toEqual({ key: "name", down: true });
  expect(press({ key: "name", down: true }, "limit")).toEqual({ key: "limit", down: true });
});

test("only the three titles of the subscription list sort; nothing is sorted before a press", () => {
  const html = renderToStaticMarkup(<View directory={directory} tab="subscriptions" />);
  const titles = html.split(`class="${css.sort}" aria-pressed="false"`).slice(1);
  expect(titles).toHaveLength(3);
  for (const title of titles) expect(title.slice(0, title.indexOf("</button>"))).toContain("<svg");
  expect(html.indexOf("Delta")).toBeLessThan(html.indexOf("Alpha"));
  expect(renderToStaticMarkup(<View directory={directory} tab="machines" />)).not.toContain(`class="${css.sort}"`);
});
