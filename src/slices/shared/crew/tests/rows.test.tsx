import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { ToolRow } from "#controls";
import { LocaleProvider } from "#locale";
import type { Directory, Member } from "@contract";
import { Persona } from "../ui/web/Persona";
import { profileCopy } from "../ui/web/profileCopy";
import View from "../ui/web/view";

const languages = ["en", "ru", "pt-BR"] as const;
type Language = (typeof languages)[number];
const mira: Member = { id: "mira", name: "Mira", role: "Officer", kind: "agent", subscriptionId: "link", prompt: "Keep it short" };
const data: Directory = {
  members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, mira],
  subscriptions: [{ id: "link", name: "Primary", provider: "Claude", profileId: "p1", machineId: "pc", ownerId: "captain", enabled: true }],
  machines: [{ id: "pc", name: "Workstation", online: true, platform: "Linux" }],
};
// The host's rows as MemberTools draws them: the same ToolRow of #controls.
const host = { en: ["Schedules", "Inbox"], ru: ["Расписание", "Входящие"], "pt-BR": ["Agendamentos", "Caixa de entrada"] };
const hostRows = (language: Language) => () => (
  <div role="region">
    {host[language].map((title) => (
      <ToolRow key={title} title={title} icon={null} open={false} onToggle={vi.fn()}>
        {title}
      </ToolRow>
    ))}
  </div>
);
const card = (language: Language, directory = data, tools = true) =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <View directory={directory} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="mira" memberTools={tools ? hostRows(language) : undefined} />
    </LocaleProvider>,
  );
/** Every row of the card: its frame class, its toggle and its title. */
const rows = (html: string) =>
  [...html.matchAll(/<section class="([^"]*)"[^>]*>\s*(<button[^>]*>)<span class="[^"]*">(?:<svg.*?<\/svg>)?<span>([^<]+)<\/span>/g)].map(
    ([, frame, toggle, title]) => ({ frame, toggle: toggle!, title }),
  );

test("the card ends with Schedule, Inbox, Work instructions in this order, all three one and the same row, in every language", () => {
  for (const language of languages) {
    const found = rows(card(language));
    expect(found.map((r) => r.title), language).toEqual([...host[language], profileCopy[language].advanced]);
    expect(new Set(found.map((r) => r.frame)).size, language).toBe(1);
  }
});

test("the work instructions open from the keyboard: a native button that says whether it is open", () => {
  const instructions = rows(card("ru")).at(-1)!;
  expect(instructions.toggle).toMatch(/^<button type="button"/);
  expect(instructions.toggle).toContain('aria-expanded="false"');
  expect(instructions.toggle).not.toContain("tabindex");
});

test("the old separate summary of the instructions is gone; the title appears once, as the row", () => {
  for (const language of languages) {
    const html = card(language);
    expect(html).not.toMatch(/<summary|<details/);
    expect(html.split(profileCopy[language].advanced).length - 1, language).toBe(1);
  }
});

test("without the host's rows the instructions row still closes the card", () => {
  expect(rows(card("en", data, false)).map((r) => r.title)).toEqual([profileCopy.en.advanced]);
});

test("a fold unmounts only the editor: the text is the card's draft, so a reopened row shows it again", () => {
  const draft = { ...mira, prompt: "Unsaved draft" };
  const html = (open: boolean) =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Persona officerId="mira" member={draft} patch={vi.fn()} readOnly={false} initiallyOpen={open} />
      </LocaleProvider>,
    );
  expect(html(false)).not.toContain("<textarea");
  expect(html(true)).toMatch(/<textarea[^>]*>Unsaved draft<\/textarea>/);
  // The one base of profiles and skills is inside the row, under the same search.
  expect(html(true)).toContain(profileCopy.en.search);
});

test("an excluded agent's instructions are read only inside the same row", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Persona officerId="mira" member={mira} patch={vi.fn()} readOnly initiallyOpen />
    </LocaleProvider>,
  );
  expect(html).not.toContain("<textarea");
  expect(html).toContain("Keep it short");
  expect(html).not.toContain(profileCopy.en.search);
});
