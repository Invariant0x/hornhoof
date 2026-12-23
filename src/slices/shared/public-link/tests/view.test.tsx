import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import apiRs from "../logic/api.rs?raw";
import relayRs from "../logic/relay.rs?raw";
import tunnelRs from "../logic/tunnel.rs?raw";
import vaultRs from "../logic/vault.rs?raw";
import { tr } from "../ui/web/labels";
import { Panel, validName, type Link } from "../ui/web/view";

test("validates one DNS label, never a destination or a path", () => {
  expect(validName("crew-21")).toBe(true);
  expect(validName("a".repeat(63))).toBe(true);
  for (const bad of ["", "a".repeat(64), "https://a", "-a", "a-", "a--b", "a.b", "crew/bridge"])
    expect(validName(bad)).toBe(false);
});

// Every sentence the server can answer with (a refusal, or the reason shown with a state) is Russian in logic/*.rs;
// the panel shows it through `tr`, so it must have an English and a Portuguese text.
const reasons = [
  ...new Set(
    [apiRs, relayRs, tunnelRs, vaultRs].flatMap((source) =>
      [...source.matchAll(/"((?:[^"\\]|\\.)*)"/g)]
        .map((m) => m[1]!.replaceAll('\\"', '"'))
        .filter((s) => /[А-Яа-яЁё]/.test(s)),
    ),
  ),
];
const CLIENT = "Недоступен компонент frpc или хранилище доверенных сертификатов.";
const TAKEN = "Адрес занят. Выберите другое имя.";
const escape = (s: string) =>
  s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#x27;");
const show = (link: Link, issue = "") =>
  renderToStaticMarkup(<Panel link={link} busy={false} issue={issue} submit={vi.fn()} refresh={vi.fn()} />);
const button = (html: string, label: string) =>
  (html.match(/<button\b[\s\S]*?<\/button>/g) ?? []).find((b) => b.replace(/<[^>]*>/g, "").trim() === label);
test("every Russian reason the server gives has an English and a Portuguese text", () => {
  expect(reasons).toContain(CLIENT);

  expect(reasons.length).toBeGreaterThanOrEqual(8);
  for (const reason of reasons) {
    expect(tr(reason, "ru"), reason).toBe(reason);
    expect(tr(reason, "en"), `en: ${reason}`).not.toBe(reason);
    expect(tr(reason, "pt-BR"), `pt-BR: ${reason}`).not.toBe(reason);
    expect(tr(reason, "pt-BR"), `pt-BR: ${reason}`).not.toBe(tr(reason, "en"));
  }
});

test("the panel shows the reason in the language of the page, for a state and for a refusal", () => {
  const unavailable = show({ state: "unavailable", message: CLIENT });
  expect(tr(CLIENT, "en")).not.toBe(CLIENT);
  expect(unavailable).toContain(escape(tr(CLIENT, "en")));
  expect(unavailable).not.toContain(CLIENT);
  expect(button(unavailable, "Retry")).toBeDefined();
  const refused = show({ state: "saved", name: "orbit" }, TAKEN);
  expect(refused).toContain(escape(tr(TAKEN, "en")));
  expect(refused).not.toContain(TAKEN);
});

test("an assigned name can be copied and renamed, never disabled or released", () => {
  const url = "https://orbit.hornhoof.org";
  const html = show({ state: "active", url });
  expect(html).toContain(url);
  expect(button(html, "Edit")).toBeDefined();
  expect(html).not.toMatch(/Disable|Restore|Release|Connect|my-team/);
  expect(button(show({ state: "configured", url }), "Edit")).toBeUndefined();
  expect(show({ state: "saved", name: "orbit" })).toContain('role="status"');
});
