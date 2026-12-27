import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Dialog as ChatDialog } from "../ui/web/WorkChatDialog";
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

test("in a group the letters of agents stand aside from those of people, only where there is more than one person", () => {
  const messages = [
    { who: "person" as const, name: "Liza", body: "Hello" },
    { who: "agent" as const, agentId: "mira", body: "Here" },
    { who: "me" as const, body: "Good" },
  ];
  const thread = { messages, draft: "", files: [], loading: false, sending: false };
  const store = new Proxy({ thread: () => thread }, { get: (own, key) => (key === "thread" ? own.thread : () => false) });
  /** Which rows of the feed stand aside, by their author. */
  const aside = (kind: "direct" | "group", crew: Record<string, Contact>) =>
    [...renderToStaticMarkup(
      <ChatDialog open={{ kind, id: kind === "group" ? "crew" : "mira" }} contacts={crew} groups={{ crew: { name: "Crew", members: ["mira"] } }}
        store={store as never} paused={false} groupPaused={false} onBack={() => undefined} onTerminal={() => undefined} onProfile={() => undefined} />,
    ).matchAll(/data-who="(\w+)" data-owned/g)].map((m) => m[1]);
  expect(aside("group", contacts)).toEqual(["agent"]);
  expect(aside("group", { mira: agent("Mira", "First officer") })).toEqual([]);
  expect(aside("direct", contacts)).toEqual([]);
});
