import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Session } from "@contract";
import { LocaleProvider } from "#locale";
import { invitation, mayLeave, origin } from "../ui/web/access";
import View, { AccountEmail, LeaveWindow } from "../ui/web";

const guest: Session = {
  setup: false,
  external: false,
  user: null,
  members: [],
  password: false,
  instance: "ship-2",
};
const token = "K".repeat(43);
test("local access needs neither a command nor a form", () => {
  const owner = renderToStaticMarkup(<View session={guest} />);
  expect(owner).not.toMatch(/<form|name="email"|HORNHOOF_INSTANCE|hornhoof-keel|Terminal/);
});
test("from outside, and signed out at the ship's computer, one enters by email and password", () => {
  for (const session of [{ ...guest, external: true }, { ...guest, closed: true }])
    for (const [language, action] of [["en", "Sign in"], ["ru", "Войти"], ["pt-BR", "Entrar"]] as const) {
      const screen = renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <View session={session} />
        </LocaleProvider>,
      );
      expect(screen).toMatch(/<input[^>]*type="email"[^>]*autoComplete="username"|<input[^>]*autoComplete="username"[^>]*type="email"/);
      expect(screen).toMatch(/<input[^>]*type="password"[^>]*autoComplete="current-password"/);
      expect(screen).toContain(action);
      expect(screen).not.toMatch(/ship-2|mail delivery|письм/);
    }
});
test("signing out is asked first, and «Cancel» stands before the action", () => {
  const nothing = () => {};
  for (const [language, cancel, leave] of [
    ["en", "Cancel", "Sign out"],
    ["ru", "Отмена", "Выйти"],
    ["pt-BR", "Cancelar", "Sair"],
  ] as const) {
    const asked = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <LeaveWindow email="mira@example.test" busy={false} onCancel={nothing} onConfirm={nothing} />
      </LocaleProvider>,
    );
    const buttons = asked
      .match(/<button(?:(?!<\/button>).)*<\/button>/g)!
      .slice(-2)
      .map((button) => button.replace(/<[^>]*>/g, ""));
    expect(buttons).toEqual([cancel, leave]);
    expect(asked).toContain("mira@example.test");
  }
  const refused = renderToStaticMarkup(
    <LeaveWindow email="mira@example.test" busy={false} refusal="Couldn’t sign out." onCancel={nothing} onConfirm={nothing} />,
  );
  expect(refused).toContain("Couldn’t sign out.");
});
test("leaving is offered to nobody who has no password to come back with", () => {
  expect([mayLeave(guest), mayLeave({ ...guest, external: true }), mayLeave({ ...guest, password: true })]).toEqual([false, false, true]);
});
test("acceptance requests only name and email, and a ship without an owner offers no form outside", () => {
  const html = renderToStaticMarkup(<View session={{ ...guest, external: true }} token={token} />);
  expect(html).toContain('name="name"');
  expect(html).toContain('name="email"');
  expect(html).toMatch(/<input[^>]*type="password"[^>]*autoComplete="new-password"[^>]*minLength="8"/);
  expect(html).not.toContain("HORNHOOF_INSTANCE");
  expect(html).not.toContain(token);
  expect(
    renderToStaticMarkup(<View session={{ ...guest, setup: true, external: true }} />),
  ).not.toContain("<form");
});
test("an invitation opened by someone signed in says to sign out first", () => {
  const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };
  const session = { ...guest, user, members: [user] };
  expect(renderToStaticMarkup(<View session={session} token={token} />)).toContain("sign out first");
  expect(renderToStaticMarkup(<View session={session} />)).not.toContain("sign out first");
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

test("one's own row shows the address and the password, each with its change, for owner and participant", () => {
  const change = async () => {};
  for (const owner of [false, true]) {
    const user = { id: owner ? "captain" : "u", email: "self@example.test", name: "Me", owner };
    const session = { ...guest, user, members: [user], external: !owner };
    const draw = (password: boolean) =>
      renderToStaticMarkup(
        <LocaleProvider initial="ru"><AccountEmail session={{ ...session, password }} change={change} /></LocaleProvider>,
      );
    expect(draw(false)).toContain(user.email);
    expect(draw(false)).toContain("Изменить почту");
    expect(draw(false)).toContain("Задать пароль");
    expect(draw(true)).toContain("Изменить пароль");
    expect(draw(true)).not.toContain("<form");
  }
  expect(renderToStaticMarkup(<AccountEmail session={guest} change={change} />)).toBe("");
});
test("the invite page says how long links live beside them and leaves the address to its own card", () => {
  const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };
  const html = renderToStaticMarkup(<View mode="invite" session={{ ...guest, user, members: [user] }} publicUrl="https://crew.example.test" />);
  expect(html).toMatch(/Active links<\/h3>[\s\S]{0,200}one-time, 24 hours/);
  expect(html).not.toMatch(/Team address|crew\.example\.test|Share it directly/);
});
