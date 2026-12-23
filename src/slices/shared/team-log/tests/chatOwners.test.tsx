import { expect, test } from "vitest";
import { workChatHtml, workChatProps } from "./workChatRender";
import { matching, type Contact } from "../ui/web/workChatState";

const agent = (name: string, role: string, person?: { id: string; name: string }, task?: string): Contact => ({
  name, role, person, task, online: true, subscription: "Codex",
});
const ivan = { id: "u1", name: "Ivan" };
const liza = { id: "u2", name: "Liza" };
const contacts = {
  mira: agent("Mira", "First officer", ivan, "Plan the release"),
  lev: agent("Lev", "Deputy", liza),
  lina: agent("Lina", "Tester", ivan),
};
/** The names the list shows, top to bottom. */
const names = (html: string) =>
  [...(html.match(/<aside.*?<\/aside>/s)?.[0] ?? "").matchAll(/<strong>(.*?)<\/strong>|<li class="[^"]*owner[^"]*">(.*?)<\/li>/g)]
    .map((m) => m[1] ?? "# " + m[2]);

test("agents stand under their person, each with the position even while working", () => {
  const html = workChatHtml(workChatProps({ contacts, selectedId: "lev" }));
  const list = html.match(/<aside.*?<\/aside>/s)?.[0] ?? "";
  expect(names(html)).toEqual(["# Ivan", "Mira", "Lina", "# Liza", "Lev"]);
  expect(list).toContain("<small>First officer</small>");
  expect(list).not.toContain("Plan the release");
});

test("with no person given the list is as it was", () => {
  const flat = { mira: agent("Mira", "First officer"), lev: agent("Lev", "Deputy") };
  const html = workChatHtml(workChatProps({ contacts: flat }));
  expect(names(html)).toEqual(["Mira", "Lev"]);
  expect(html).not.toContain("data-owned");
});

test("the name of a person finds their agents", () => {
  expect(matching(contacts, "liza")).toEqual(["lev"]);
});
