import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { ProviderName } from "@contract";
import { endpoint as localBase, selectedProfile, type Catalog } from "../ui/web/client";
import { LinkForm } from "../ui/web/ProviderLink";
import { words } from "../ui/web/wording";
// The list of `Select` exists only while it is open: a native one shows in static markup what is offered.
vi.mock("#controls", async (original) => ({
  ...(await original<typeof import("#controls")>()),
  Select: (p: import("#controls").SelectProps) => (
    <select aria-label={p["aria-label"]} defaultValue={p.value}>
      {p.options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
    </select>
  ),
}));

// Codex API (contract v2 §0): a profile the owner makes by an explicit choice of «Codex API», key only, at the
// sealed OpenAI endpoint. The old Codex/ChatGPT and OpenAI API never turn into it, and it never turns into them.

const form = (provider: ProviderName, catalog: Catalog, locale: "en" | "ru" | "pt-BR" = "en", name: string = provider) =>
  renderToStaticMarkup(
    <LocaleProvider initial={locale}>
      <LinkForm endpoint={localBase} provider={provider} name={name} initialCatalog={catalog} onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
    </LocaleProvider>,
  );

const mixed: Catalog = {
  active: "a1",
  profiles: [
    { id: "c1", name: "Key One", kind: "codex_api", calls: 0, limit: 0, week: 0 },
    { id: "p1", name: "Sub Two", kind: "plan", calls: 0, limit: 0, week: 0 },
    { id: "a1", name: "Old Three", kind: "api", calls: 0, limit: 0, week: 0 },
  ],
};

test("«Codex API» offers only Codex API profiles, and Codex, ChatGPT and OpenAI API never offer one", () => {
  const codex = form("Codex API", mixed);
  expect(codex).toContain("Key One");
  expect(codex).not.toContain("Sub Two");
  expect(codex).not.toContain("Old Three");
  for (const old of ["Codex", "ChatGPT", "OpenAI API"] as const) {
    const html = form(old, mixed);
    expect(html, old).not.toContain("Key One");
    expect(html, old).toContain(old === "OpenAI API" ? "Old Three" : "Sub Two");
  }
});

test("a profile of another kind is never confirmed as Codex API, nor a Codex API one as another kind", () => {
  for (const active of ["p1", "a1"]) expect(() => selectedProfile({ ...mixed, active }, "codex_api")).toThrow(words.en.changed);
  for (const kind of ["plan", "api", "custom_api"] as const)
    expect(() => selectedProfile({ ...mixed, active: "c1" }, kind), kind).toThrow(words.en.changed);
  expect(selectedProfile({ ...mixed, active: "c1" }, "codex_api").id).toBe("c1");
});

test("a new Codex API profile asks only for a key, with a short line of its own in three languages", () => {
  const empty: Catalog = { active: "", profiles: [] };
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const html = form("Codex API", empty, locale);
    expect(html).toContain('id="model-setup"');
    expect(html).toMatch(/id="model-address-fields"[^>]*hidden/);
    expect(html).toMatch(/<input[^>]*name="key"[^>]*required|<input[^>]*required[^>]*name="key"/);
    const line = words[locale].codex_api;
    expect(html).toContain(line.replaceAll("'", "&#x27;"));
    expect(line).not.toContain(":");
    expect([...line].length).toBeLessThanOrEqual(90);
    if (locale !== "ru") expect(line).not.toMatch(/[а-яё]/i);
  }
  expect(words.ru.codex_api).toBe("Только для задач Codex, по ключу OpenAI API. Без чата и терминала.");
  // The old dialogs keep their own words and their own sign-in.
  expect(form("Codex", empty)).not.toContain(words.en.codex_api);
  expect(form("OpenAI API", empty)).not.toContain(words.en.codex_api);
});
