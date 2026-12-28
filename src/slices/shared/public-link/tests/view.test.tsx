import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import apiRs from "../logic/api.rs?raw";
import relayRs from "../logic/relay.rs?raw";
import said from "../contract/said.json";
import { ensureAddress, Panel, validName, type Link } from "../ui/web/view";

test("validates one DNS label, never a destination or a path", () => {
  expect(validName("crew-21")).toBe(true);
  expect(validName("a".repeat(63))).toBe(true);
  for (const bad of ["", "a".repeat(64), "https://a", "-a", "a-", "a--b", "a.b", "crew/bridge"])
    expect(validName(bad)).toBe(false);
});

const CLIENT = "The frpc component or the trusted certificate store is unavailable.";
const TAKEN = "The address is taken. Choose another name.";
const escape = (s: string) =>
  s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#x27;");
const show = (link?: Link | null, issue = "") =>
  renderToStaticMarkup(<Panel link={link} busy={false} issue={issue} submit={vi.fn()} refresh={vi.fn()} take={vi.fn()} />);
const button = (html: string, label: string) =>
  (html.match(/<button\b[\s\S]*?<\/button>/g) ?? []).find((b) => b.replace(/<[^>]*>/g, "").trim() === label);
test("every sentence with a translation is one the server says", () => {
  for (const sentence of Object.keys(said)) expect(apiRs + relayRs, sentence).toContain(`"${sentence}"`);
});

test("the panel shows the refusal it was given", () => {
  const none = show(undefined, CLIENT);
  expect(none).toContain(escape(CLIENT));
  expect(button(none, "Try again")).toBeDefined();
  const refused = show({ state: "active", url: "https://orbit.hornhoof.org", open: true }, TAKEN);
  expect(refused).toContain(escape(TAKEN));
});

test("an assigned name can be copied and renamed, never disabled or released", () => {
  const url = "https://orbit.hornhoof.org";
  const html = show({ state: "active", url, open: true });
  expect(html).toContain(url);
  expect(button(html, "Edit")).toBeDefined();
  expect(html).not.toMatch(/Disable|Restore|Release|Connect|my-team/);
  expect(button(show({ state: "configured", url, open: true }), "Edit")).toBeUndefined();
  expect(show()).toContain('role="status"');
});

test("an address without its certificate says it is not open yet", () => {
  const url = "https://orbit.hornhoof.org";
  expect(show({ state: "active", url, open: false })).toContain("The address is not open yet.");
  expect(show({ state: "active", url, open: true })).not.toContain("not open yet");
});

test("a ship with no address takes one only by the button", () => {
  expect(button(show(null), "Get an address")).toBeDefined();
  expect(button(show(null), "Edit")).toBeUndefined();
  const member = renderToStaticMarkup(
    <Panel member link={null} busy={false} issue="" submit={vi.fn()} refresh={vi.fn()} take={vi.fn()} />);
  expect(member).toContain("Ask the captain to open the external address");
  expect(button(member, "Get an address")).toBeUndefined();
});

test("a member reads a taken address and is given no button to change it", () => {
  const link: Link = { state: "active", url: "https://team.hornhoof.org", open: true };
  const html = renderToStaticMarkup(<Panel member link={link} busy={false} issue="" submit={vi.fn()} refresh={vi.fn()} take={vi.fn()} />);
  expect(button(show(link), "Edit")).toBeDefined();
  expect(button(html, "Edit")).toBeUndefined();
  expect(html).toContain(link.url);
});

test("a member who needs an address the ship has not is told to ask the captain", async () => {
  vi.stubGlobal("fetch", async () => Response.json({ error: "Only for the owner" }, { status: 403 }));
  try {
    await expect(ensureAddress()).rejects.toThrow("Ask the captain to open the external address");
  } finally {
    vi.unstubAllGlobals();
  }
});
