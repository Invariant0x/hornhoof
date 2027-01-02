import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { AtWork } from "#controls";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";

const ten = Array.from({ length: 10 }, (_, i) => `a${i}`);
const directory: Directory = {
  members: [{ id: "owner", name: "Ivan", role: "Captain", kind: "human" as const }, ...ten.map((id) => ({ id, name: "Name " + id, role: "Analyst", kind: "agent" as const, subscriptionId: "sub" }))],
  machines: [{ id: "local", name: "Mac", platform: "Docker", online: true }],
  subscriptions: [{ id: "sub", provider: "Codex", name: "Orbit", ownerId: "owner", profileId: "p", machineId: "local", enabled: true }],
};

test("of ten on the team only the three in a turn wear the sign and say that they work", () => {
  const profiles = Object.fromEntries(ten.map((id) => [id, { online: true, task: "Task of " + id }]));
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <AtWork.Provider value={new Map(["a1", "a4", "a7"].map((id) => [id, undefined]))}>
        <View directory={directory} onChange={vi.fn()} profiles={profiles as never} />
      </AtWork.Provider>
    </LocaleProvider>,
  );
  expect(html.match(/data-work-sign/g)).toHaveLength(3);
  expect([...html.matchAll(/>Working on: Task of (a\d)</g)].map((m) => m[1]).sort()).toEqual(["a1", "a4", "a7"]);
  // The others keep their task as it was.
  expect(html).toContain(">Task of a0<");
});
