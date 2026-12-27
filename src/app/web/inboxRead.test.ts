import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { WorldlessNav } from "./shell";
import type { Directory } from "@contract";
import { publicLine } from "../../slices/shared/inbox/ui/web";
import { consentWords, storedAnswer } from "../../slices/shared/team-log/ui/web";
import { createChatActions } from "./actions";
import { loadChatOf, type ChatNow } from "./officerChat";

// READ (F08/F54): one summary of unread lines for every screen; the host keeps the line IDs it shows and marks a
// conversation read only through what WorkChat and the Bridge report; the latest line is the chat's own text.
const directory: Directory = {
  members: [
    { id: "mira", kind: "agent", name: "Mira", role: "Officer", subscriptionId: "s" },
    { id: "kai", kind: "agent", name: "Kai", role: "Engineer", subscriptionId: "s" },
  ],
  subscriptions: [{ id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "p" }],
  machines: [{ id: "x", name: "Mac", online: true, platform: "macOS" }],
};
const tool = "\n```hornhoof-tool\n{\"x\":1}\n```";
const stripTool = (text: string) => text.replace(/\n```hornhoof-tool[\s\S]*?```/g, "");

function host(conversation: { letterId: string; role: "user" | "assistant"; text: string }[], over: Partial<ChatNow> = {}) {
  const page = vi.fn(async () => ({ conversation: conversation.map((l) => ({ ...l, senderId: "u", scope: "direct:u" })) }));
  const now: ChatNow = {
    inbox: { page },
    canLink: true,
    confirmed: false,
    owner: true,
    directory,
    officerId: "mira",
    server: { session: { user: { id: "u" } } },
    mission: { thread: { kind: "main" }, serial: 1, restore: vi.fn() },
    readLine: (_, text) => stripTool(text),
    ...over,
  };
  return now;
}

describe("READ host: the line IDs of a loaded chat", () => {
  it("the officer's lines carry their letter ID; the held answer carries none, and nothing is written for the agent", async () => {
    const now = host(
      [
        { letterId: "L1", role: "user", text: "To Mars" },
        { letterId: "L1", role: "assistant", text: "Mars it is." + tool },
      ],
      { held: "Why not Venus?" },
    );
    const shown = await loadChatOf("mira", () => now);
    expect(shown.map((b) => [b.body, b.id])).toEqual([
      ["To Mars", "L1"],
      ["Mars it is.", "L1"],
      ["Why not Venus?", undefined],
    ]);
    expect(shown.filter((b) => b.id).at(-1)?.body).toBe("Mars it is.");
  });

  it("another agent's lines carry their letter ID too", async () => {
    const now = host([
      { letterId: "A1", role: "user", text: "Status?" },
      { letterId: "A1", role: "assistant", text: "Green." },
      { letterId: "A2", role: "user", text: "And now?" },
    ]);
    expect((await loadChatOf("kai", () => now)).map((b) => b.id)).toEqual(["A1", "A1", "A2"]);
  });
});

describe("READ host: one summary for every screen", () => {
  it("the worldless tabs show the unread count of the one summary", () => {
    const tabs = (unread?: number) =>
      renderToStaticMarkup(createElement(WorldlessNav, { page: "tasks", go: () => undefined, unread, labels: { chat: "Центр связи", tasks: "Задачи", crew: "Команда", settings: "Настройки" } }));
    expect(tabs(3)).toContain("Центр связи<span data-unread=\"\"> · 3</span>");
    expect(tabs(0)).not.toContain("data-unread");
    expect(tabs()).not.toContain("data-unread");
  });

  it("the latest line is the chat's own public text for that ID, whole: no cut, no …", async () => {
    const long = "Mars it is 🚀. ".repeat(40).trim();
    const now = host([
      { letterId: "L1", role: "user", text: "To Mars" },
      { letterId: "L1", role: "assistant", text: long + tool },
    ]);
    const line = (await loadChatOf("mira", () => now)).find((b) => b.id === "L1" && b.who === "mira");
    if (!line) throw Error("the officer's line L1 is not in the loaded chat");
    expect(publicLine(long + tool, "mira", (_, text) => stripTool(text))).toBe(line.body);
    expect(line.body.endsWith("…")).toBe(false);
});
});

it("a stored answer that ends with a command shows its words and what speaks to a person, never the block", () => {
  const { parseChatAction } = createChatActions([]);
  const line = (raw: string) => storedAnswer(raw, consentWords.en, (answer) => parseChatAction(answer, directory, "mira", "", ""));
  const block = (command: object) => "```json\n" + JSON.stringify(command) + "\n```";
  const reminder = { action: "schedule", order: "Check the crew.", minutes: 10 };
  expect(line("I will check.\n\n" + block(reminder))).toBe("I will check.");
  // A reminder is set without the person: with no words of the agent the line says what and when.
  expect(line(block(reminder))).toBe("Every 10 min: Check the crew.");
  expect(line(block({ action: "decision", text: "Mars or Venus?" }))).toBe(consentWords.en.noRoute);
  expect(line('A plain answer with {"action": 1} inside.')).toBe('A plain answer with {"action": 1} inside.');
});
