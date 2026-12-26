import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import View from "../ui/web/view";

const roster = vi.hoisted(() => ({ computers: undefined as unknown }));
vi.mock("../ui/web/Roster", async (original) => ({
  ...(await original<typeof import("../ui/web/Roster")>()),
  default: (props: { computers?: unknown }) => {
    roster.computers = props.computers;
    return null;
  },
}));

const directory: Directory = {
  members: [{ id: "captain", name: "Ivo", role: "Captain", kind: "human" }, { id: "kai", name: "Kai", role: "Engineer", kind: "agent" }],
  subscriptions: [],
  machines: [{ id: "local", name: "Ship", platform: "Docker", online: true }],
};

/** `canLink` is false for everyone who is not on the ship's own page. */
const offered = (onChange?: () => void) => {
  roster.computers = undefined;
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={directory} canLink={false} onChange={onChange} />
    </LocaleProvider>,
  );
  return roster.computers;
};

test("F98: the captain moves agents between computers from a phone and the published address", () => {
  expect(offered(vi.fn())).toBeDefined();
});

test("F98: who may not change the crew is offered no move", () => {
  expect(offered()).toBeUndefined();
});
