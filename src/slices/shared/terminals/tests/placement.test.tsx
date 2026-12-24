import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { copy } from "../ui/web/copy";
import View from "../ui/web/view";
import { Frame } from "../ui/web/frame";
import frameSource from "../ui/web/frame.tsx?raw";
import viewSource from "../ui/web/view.tsx?raw";

const directory: Directory = {
  members: [{ id: "a", kind: "agent", name: "Alice", role: "Analyst", model: "gpt-5", subscriptionId: "s" }],
  subscriptions: [{ id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "confirmed" }],
  machines: [{ id: "x", name: "Mac x", online: true, platform: "macOS" }],
};

test("on a page the terminal is a region under the host's header, not a dialog over it", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View directory={directory} memberId="a" placement="page" onBack={vi.fn()} />
      </LocaleProvider>,
    );
    expect(html.startsWith("<section"), language).toBe(true);
    expect(html).toContain('data-placement="page"');
    expect(html).not.toContain("<dialog");
    // The way back is on screen in every language.
    expect(html).toContain(copy[language].back);
    expect(html).toContain(`aria-label="${copy[language].title} · Alice"`);
  }
});

test("on a page the profile card is named as the way back", () => {
  const html = renderToStaticMarkup(<View directory={directory} memberId="a" placement="page" returnTo="profile" onBack={vi.fn()} />);
  expect(html).toContain(copy.en.backProfile);
});

test("without a placement the terminal keeps its full-screen dialog", () => {
  const html = renderToStaticMarkup(<View directory={directory} memberId="a" onBack={vi.fn()} />);
  expect(html.startsWith("<dialog")).toBe(true);
  expect(html).not.toContain("data-placement");
});

test("on a page Escape stays with the console: only the dialog turns its cancel into the way back", () => {
  // Esc is a key of vim, less and every CLI menu; a page has no cancel event to borrow it.
  expect(frameSource).toMatch(/onCancel=/);
  for (const source of [frameSource, viewSource]) expect(source).not.toMatch(/key === "Escape"/);
});

test("F66: with keys reaching the console the bar has no typing badge or keyboard; back and refresh stay; view-only keeps its eye", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const w = copy[language];
    const bar = (flags: { typing?: boolean; readOnly?: boolean }) =>
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <Frame name="Lara" state="live" stateName="live" placement="page" onBack={vi.fn()} onRefresh={vi.fn()} {...flags}>
            <div />
          </Frame>
        </LocaleProvider>,
      );
    const typing = bar({ typing: true });
    expect(typing, language).toContain(w.back);
    expect(typing, language).toContain(w.refresh);
    expect(typing, language).not.toContain("lucide-keyboard");
    expect(typing, language).not.toContain("data-typing");
    expect(typing, language).not.toContain(w.readOnly);
    for (const gone of ["Typing on", "Ввод включён", "Digitação ativada"]) expect(typing, language).not.toContain(gone);
    expect(Object.keys(w), language).not.toContain("typing");
    expect(Object.keys(w), language).not.toContain("typeNote");
    const viewing = bar({ readOnly: true });
    expect(viewing, language).toContain(w.back);
    expect(viewing, language).toContain(w.refresh);
    expect(viewing, language).toContain(w.readOnly);
    expect(viewing, language).toContain("lucide-eye");
  }
});
