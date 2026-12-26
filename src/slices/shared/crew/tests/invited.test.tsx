// An invited person sees the whole crew and changes their own subscriptions only.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { isOwn, mayChange } from "../ui/web/connectionFlow";

const sub = (id: string, ownerId: string, machineId: string) => ({
  id, ownerId, machineId, name: id, provider: "Claude", profileId: "p-" + id, enabled: true,
});
const data: Directory = {
  members: [
    { id: "captain", kind: "human", name: "Cap", role: "Captain" },
    { id: "vasya", kind: "human", name: "Vasya", role: "Member" },
  ],
  machines: [
    { id: "local", name: "Ship", platform: "Docker", online: true, ownerId: "captain" },
    { id: "tower", name: "Tower", platform: "Linux", online: true, ownerId: "vasya" },
  ],
  subscriptions: [sub("Mine", "vasya", "tower"), sub("Theirs", "captain", "local")],
};
const panel = (viewer: string | undefined, card?: string) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} viewer={viewer} tab="subscriptions" initialCardId={card}
        onChange={vi.fn()} onLive={vi.fn()} canLink />
    </LocaleProvider>,
  );
const open = (html: string, label: string) =>
  new RegExp(`<button(?![^>]*disabled)[^>]*>(?:(?!</button>).)*${label}</button>`).test(html);

test("they see every subscription and its computer, and change only their own", () => {
  const list = panel("vasya");
  for (const shown of ["Mine", "Theirs", "Tower", "Ship"]) expect(list).toContain(shown);
  expect(open(panel("vasya", "Mine"), "Edit")).toBe(true);
  expect(open(panel("vasya", "Theirs"), "Edit")).toBe(false);
  // The captain changes both.
  for (const card of ["Mine", "Theirs"]) expect(open(panel(undefined, card), "Edit")).toBe(true);
  expect([mayChange(data, "vasya", "vasya"), mayChange(data, "vasya", "captain"), mayChange(data, "vasya")])
    .toEqual([true, false, false]);
  // A sign-in is made again by its person alone: the captain changes Vasya's, and does not sign it in.
  expect([isOwn(data, undefined, "captain"), isOwn(data, undefined, "vasya"), isOwn(data, "vasya", "vasya")])
    .toEqual([true, false, true]);
});
