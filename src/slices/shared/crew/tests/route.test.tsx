import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { CrewPanelProps, Directory } from "@contract";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";

// U1-2 (the captain via Liza and fork-p3): the host keeps the crew panel in the address — #/crew, #/crew/subscriptions,
// #/crew/devices, #/crew/<id>. The panel opens on the host's `tab` and follows it, tells `onTab` when the user switches,
// and tells `onOpenMember` which card is open (ported from d691aba6 + 10857699). SSR only: the callbacks are wired in
// view.tsx `navigate`; the host's own test drives them.
const crew: Directory = {
  members: [
    { id: "captain", kind: "human", name: "Owner", role: "Captain" },
    { id: "mira", kind: "agent", name: "Rosa", role: "First officer", subscriptionId: "cl", machineId: "mac", effort: "auto" },
    { id: "kim", kind: "agent", name: "Kim", role: "Analyst", subscriptionId: "km", machineId: "mac" },
  ],
  machines: [{ id: "mac", name: "Mac", platform: "macOS", online: true }],
  subscriptions: [
    { id: "cl", name: "Claude", provider: "Claude", ownerId: "captain", machineId: "mac", enabled: true, profileId: "p-cl" },
    { id: "km", name: "Kimi", provider: "Kimi", ownerId: "captain", machineId: "mac", enabled: true, profileId: "p-km" },
  ],
};
const render = (props: Partial<CrewPanelProps>) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={crew} onChange={vi.fn()} onOpenMember={vi.fn()} onTab={vi.fn()} {...props} />
    </LocaleProvider>,
  );
const pressed = (html: string) => [...html.matchAll(/aria-label="([^"]+) \d+" aria-pressed="true"/g)].map((m) => m[1]);

test("an open card keeps the hierarchy owner → subscription and machine → member on the left, the member marked", () => {
  const html = render({ initialMemberId: "mira" });
  expect(html).toContain('data-list="members"');
  expect(html).toContain('data-group="owner"');
  expect(html.match(/aria-current="true"/g)).toHaveLength(1);
});

test("the panel opens on the host's subtab: Team by default, Subscriptions, Devices", () => {
  expect(pressed(render({}))).toEqual(["Team"]);
  expect(pressed(render({ tab: "members" }))).toEqual(["Team"]);
  expect(pressed(render({ tab: "subscriptions" }))).toEqual(["Subscriptions"]);
  expect(pressed(render({ tab: "machines" }))).toEqual(["Devices"]);
});

test("adding opens Subscriptions, and a member's address opens Team, whatever the subtab", () => {
  expect(pressed(render({ tab: "machines", startAdding: true }))).toEqual(["Subscriptions"]);
  expect(pressed(render({ tab: "machines", initialMemberId: "kim" }))).toEqual(["Team"]);
});

test("the address of a subscription or computer opens its card", () => {
  expect(render({ tab: "machines", initialCardId: "mac" })).toContain("Back to list");
  expect(render({ tab: "subscriptions", initialCardId: "km" })).toContain("Back to list");
  expect(render({ tab: "machines" })).not.toContain("Back to list");
});

test("the address of the phones opens the phones of Devices", () => {
  const phonePanel = <b>paired phones</b>;
  expect(render({ tab: "machines", initialCardId: "phones", phonePanel })).toContain("paired phones");
  expect(render({ tab: "machines", phonePanel })).not.toContain("paired phones");
});
