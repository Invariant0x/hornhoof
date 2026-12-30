import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory, Session } from "@contract";
import { LocaleProvider } from "#locale";
import { reachable } from "../ui/web/aboard";
import { mergePeople } from "../ui/web/people";
import { profileCopy } from "../ui/web/profileCopy";
import View from "../ui/web/view";

const session: Session = {
  user: { id: "cap", name: "Alex", email: "alex@example.test", owner: true },
  setup: false,
  external: false,
  members: [
    { id: "cap", name: "Alex", email: "alex@example.test", owner: true },
    { id: "bo", name: "Bo", email: "bo@example.test", owner: false, excluded: { at: 1_700_000_000_000, by: "cap" } },
    { id: "cy", name: "Cy", email: "cy@example.test", owner: false },
  ],
};
const empty: Directory = { members: [], machines: [], subscriptions: [] };

test("a person removed from the team keeps the server's mark; the others have none", () => {
  const people = mergePeople(empty, session).members;
  expect(people.find((m) => m.id === "bo")?.excluded).toEqual({ at: 1_700_000_000_000, by: "cap" });
  expect(people.find((m) => m.id === "cy")).not.toHaveProperty("excluded");
  // A person let back in loses an old mark the saved directory still had.
  const back = mergePeople({ ...empty, members: [{ id: "bo", kind: "human", name: "Bo", role: "Member", excluded: { at: 1, by: "cap" } }] }, {
    ...session,
    members: session.members.map((m) => (m.id === "bo" ? { ...m, excluded: undefined } : m)),
  });
  expect(back.members.find((m) => m.id === "bo")?.excluded).toBeUndefined();
});

test("a removed person is not listed as aboard; an old link opens a read-only card marked removed, without actions", () => {
  const crew = mergePeople(empty, session);
  const render = (initialMemberId?: string) =>
    renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View directory={crew} initialMemberId={initialMemberId} onChange={vi.fn()} onExclude={vi.fn()} onTerminal={vi.fn()} />
      </LocaleProvider>,
    );
  // With a card open the members' tree stands beside it: the removed person is not in it.
  const list = render("cy");
  expect(list).toContain("Cy");
  expect(list).not.toContain(">Bo<");
  const card = render("bo");
  expect(card).toContain(profileCopy.ru.excluded);
  expect(card).toContain("<fieldset disabled");
  expect(card).not.toContain("data-danger");
  expect(card).not.toMatch(/type="submit"/);
});

test("whatever else the saved record holds is kept", () => {
  const saved = { ...empty, timeZone: "Europe/Paris", laterField: { kept: true } };
  expect(mergePeople(saved, session)).toMatchObject({ timeZone: "Europe/Paris", laterField: { kept: true } });
});

test("saved computer names survive both session reload and fleet polling by id", () => {
  const login = { ...session, machineName: "Host" };
  const remote = { id: "b".repeat(64), platform: "Docker", name: "Node", online: true };
  const fresh = reachable(mergePeople(empty, login), [remote]);
  expect(fresh.machines.map((m) => m.name)).toEqual(["Host", "Node"]);
  const saved = { ...fresh, machines: fresh.machines.map((m) => ({ ...m, name: m.id === "local" ? "Pro" : "Air" })) };
  expect(reachable(saved, [remote]).machines[1]?.name).toBe("Air");
  const restored = mergePeople(saved, login);
  const other = { ...remote, id: "c".repeat(64) };
  const seen = reachable(restored, [other, { ...remote, online: false, ownerId: "cy" }]);
  expect(seen.machines.map((m) => m.name)).toEqual(["Pro", "Node", "Air"]);
  expect(seen.machines[2]).toMatchObject({ online: false, ownerId: "cy" });
  expect(reachable(restored, []).machines.map((m) => m.name)).toEqual(["Pro"]);
});
