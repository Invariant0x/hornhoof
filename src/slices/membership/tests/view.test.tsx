import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Session } from "@contract";
import { LocaleProvider } from "#locale";
import { invitation, origin, ownerCommand } from "../ui/web/access";
import View from "../ui/web/view";

const guest: Session = {
  setup: false,
  external: false,
  user: null,
  members: [],
  mailReady: false,
  instance: "ship-2",
};
const token = "K".repeat(43);
test("the owner command is local only and the mail flow has no password", () => {
  const owner = renderToStaticMarkup(<View session={guest} />);
  const remote = renderToStaticMarkup(<View session={{ ...guest, external: true }} />);
  expect(owner).toContain("HORNHOOF_INSTANCE=ship-2 sh ~/Downloads/hornhoof-keel.sh login");
  expect(remote).not.toContain("HORNHOOF_INSTANCE");
  expect(remote).not.toContain("ship-2");
  expect(ownerCommand("unsafe value")).toBe(
    "HORNHOOF_INSTANCE=keel sh ~/Downloads/hornhoof-keel.sh login",
  );
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const screen = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View session={{ ...guest, mailReady: true }} />
      </LocaleProvider>,
    );
    expect(screen).toContain('name="email"');
    expect(screen).not.toMatch(/password|HORNHOOF_INSTANCE/);
    expect(screen).toContain(
      { en: "Email me a link", ru: "Получить ссылку", "pt-BR": "Receber link" }[language],
    );
  }
});
test("registration and acceptance request only name and email", () => {
  const setup = renderToStaticMarkup(<View session={{ ...guest, setup: true }} />);
  const join = renderToStaticMarkup(<View session={{ ...guest, external: true }} token={token} />);
  for (const html of [setup, join]) {
    expect(html).toContain('name="name"');
    expect(html).toContain('name="email"');
    expect(html).not.toMatch(/password|HORNHOOF_INSTANCE/);
    expect(html).not.toContain(token);
  }
  expect(
    renderToStaticMarkup(<View session={{ ...guest, setup: true, external: true }} />),
  ).not.toContain("<form");
});
test("only owners see personal and invitation links, both use fragments", () => {
  const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };
  const member = { ...user, owner: false, id: "member", email: "other@example.test" };
  const session = { ...guest, user, members: [user, member] };
  const controls = renderToStaticMarkup(<View mode="invite" session={session} />);
  expect(controls).toContain("Existing member");
  expect(
    renderToStaticMarkup(<View mode="invite" session={{ ...session, user: member }} />),
  ).not.toContain("Create link");
  const remote = origin("http://localhost:3000", "https://crew.example.test/path?q=other");
  expect(invitation(remote.value, token)).toBe("https://crew.example.test/#invite=" + token);
  expect(invitation(remote.value, token, true)).toBe("https://crew.example.test/#login=" + token);
  expect(origin("http://localhost", "https://name@crew.example.test").local).toBe(true);
  expect(() => invitation(remote.value, "a&next=b")).toThrow();
});
