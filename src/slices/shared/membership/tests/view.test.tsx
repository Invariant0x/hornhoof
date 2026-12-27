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
  mailReady: false,
  instance: "ship-2",
};
const token = "K".repeat(43);
test("local access needs neither a command nor a form, and mail sign-in has no password", () => {
  const owner = renderToStaticMarkup(<View session={{ ...guest, mailReady: true }} />);
  expect(owner).not.toContain('name="email"');
  const remote = renderToStaticMarkup(<View session={{ ...guest, external: true }} />);
  expect(owner).not.toMatch(/<form|HORNHOOF_INSTANCE|hornhoof-keel|Terminal/);
  expect(remote).not.toContain("ship-2");
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const screen = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View session={{ ...guest, mailReady: true, external: true }} />
      </LocaleProvider>,
    );
    expect(screen).toContain('name="email"');
    expect(screen).not.toMatch(/password|HORNHOOF_INSTANCE/);
    expect(screen).toContain(
      { en: "Email me a link", ru: "Получить ссылку", "pt-BR": "Receber link" }[language],
    );
  }
});
test("signed out at the ship's computer, it asks for the mail instead of opening by itself", () => {
  const closed = renderToStaticMarkup(<View session={{ ...guest, mailReady: true, closed: true }} />);
  expect(closed).toContain('name="email"');
});
test("signing out is asked first, with the address the link goes to and «Cancel» before the action", () => {
  const nothing = () => {};
  for (const [language, cancel, leave, opened] of [
    ["en", "Cancel", "Sign out", "opened on this device"],
    ["ru", "Отмена", "Выйти", "открытой на этом устройстве"],
    ["pt-BR", "Cancelar", "Sair", "aberto neste dispositivo"],
  ] as const) {
    const asked = (here: boolean) =>
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <LeaveWindow email="mira@example.test" here={here} busy={false} onCancel={nothing} onConfirm={nothing} />
        </LocaleProvider>,
      );
    const buttons = asked(false)
      .match(/<button(?:(?!<\/button>).)*<\/button>/g)!
      .slice(-2)
      .map((button) => button.replace(/<[^>]*>/g, ""));
    expect(buttons).toEqual([cancel, leave]);
    expect(asked(false)).toContain("mira@example.test");
    expect(asked(false)).not.toContain(opened);
    expect(asked(true)).toContain(opened);
  }
  const refused = renderToStaticMarkup(
    <LeaveWindow email="mira@example.test" here={false} busy={false} refusal="Couldn’t sign out." onCancel={nothing} onConfirm={nothing} />,
  );
  expect(refused).toContain("Couldn’t sign out.");
});
test("leaving is offered to nobody on a ship that cannot send the way back", () => {
  expect([mayLeave(guest), mayLeave({ ...guest, external: true }), mayLeave({ ...guest, mailReady: true })]).toEqual([false, false, true]);
});
test("acceptance requests only name and email, and a ship without an owner offers no form outside", () => {
  const html = renderToStaticMarkup(<View session={{ ...guest, external: true }} token={token} />);
  expect(html).toContain('name="name"');
  expect(html).toContain('name="email"');
  expect(html).not.toMatch(/password|HORNHOOF_INSTANCE/);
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

test("an account shows its own email and the same change action for owner and participant", () => {
  for (const owner of [false, true]) {
    const user = { id: owner ? "captain" : "u", email: "self@example.test", name: "Me", owner };
    const session = { ...guest, user, members: [user], mailReady: true, external: !owner };
    const html = renderToStaticMarkup(<LocaleProvider initial="ru"><AccountEmail session={session} /></LocaleProvider>);
    expect(html).toContain(user.email);
    expect(html).toContain("Изменить почту");
    expect(html).not.toContain("<form");
    const offline = renderToStaticMarkup(<AccountEmail session={{ ...session, mailReady: false }} />);
    expect(offline).toContain("Email delivery is not configured");
    expect(offline).not.toContain("<button");
  }
  expect(renderToStaticMarkup(<AccountEmail session={guest} />)).toBe("");
});
test("the invite page says how long links live beside them and leaves the address to its own card", () => {
  const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };
  const html = renderToStaticMarkup(<View mode="invite" session={{ ...guest, user, members: [user] }} publicUrl="https://crew.example.test" />);
  expect(html).toMatch(/Active links<\/h3>[\s\S]{0,200}one-time, 24 hours/);
  expect(html).not.toMatch(/Team address|crew\.example\.test|Share it directly/);
});
