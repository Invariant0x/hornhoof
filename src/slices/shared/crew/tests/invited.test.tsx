// An invited person sees the whole crew and changes their own subscriptions only.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import type { MoveProps, Transfers } from "../ui/web/Transfers";
import { isOwn, mayChange } from "../ui/web/connectionFlow";

/** The drag between subscriptions, as the list was last given it. */
const drag = vi.hoisted(() => ({ last: undefined as unknown }));
vi.mock("../ui/web/Transfers", async (original) => {
  const real = await original<typeof import("../ui/web/Transfers")>();
  return { ...real, useTransfers: (props: MoveProps) => {
    const moves = real.useTransfers(props);
    if (!props.carry) drag.last = { ...props, ...moves };
    return moves;
  } };
});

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
const panel = (viewer: string | undefined, card?: string, directory = data) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={directory} viewer={viewer} tab="subscriptions" initialCardId={card}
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

test("they carry an agent of theirs between their own subscriptions, and nobody else's", () => {
  const agent = (id: string, subscriptionId: string) => ({ id, name: id, role: "Engineer", kind: "agent" as const, subscriptionId });
  const team = {
    ...data,
    members: [...data.members, agent("mira", "Mine"), agent("kai", "Theirs")],
    subscriptions: [...data.subscriptions, sub("Second", "vasya", "tower")],
  };
  const carried = (viewer?: string) => {
    panel(viewer, undefined, team);
    const moves = drag.last as MoveProps & Transfers;
    return ["mira", "kai"].map((id) => {
      const person = team.members.find((m) => m.id === id)!;
      return moves.grip(person).disabled ? [] : ["Mine", "Second", "Theirs", ""].filter((to) => moves.fits!(person, to));
    });
  };
  expect(carried("vasya")).toEqual([["Mine", "Second", ""], []]);
  const all = ["Mine", "Second", "Theirs", ""];
  expect(carried()).toEqual([all, all]);
});
