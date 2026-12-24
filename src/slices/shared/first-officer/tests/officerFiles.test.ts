// F08 MEDIA to the first officer: the files the captain sends go with the letter as a trailing block, the way
// inbox binds them and providers hands them to the CLI; the goal, the prompt's own text and the records never see them.
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { discuss } from "../ui/web/mission";
import type { Discussion, Line } from "../ui/web/plan";

const team: Directory = {
  members: [{ id: "mira", name: "Mira", role: "First officer", kind: "agent", skills: [] }],
  subscriptions: [],
  machines: [],
};
const FILES = [
  "[[hh-file:0123456789abcdef0123456789abcdef:5:image%2Fpng:photo.png]]",
  "[[hh-file:fedcba9876543210fedcba9876543210:9:audio%2Fwebm:voice.webm]]",
];

async function turn(thread: Discussion, files?: readonly string[]) {
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _visible: string) => "Понял, смотрю.");
  const reply = await discuss(thread, "Вот макет главной страницы", send, "", team, "ru", undefined, files);
  const [prompt, history, visible] = send.mock.calls[0] ?? ["", [], ""];
  return { reply, prompt, history, visible };
}

test("the files go after the prompt and after the visible text, as the letter's trailing block", async () => {
  const thread: Discussion = { kind: "main" };
  const plain = await turn(thread);
  const withFiles = await turn(thread, FILES);
  const block = "\n\n" + FILES.join("\n");
  expect(withFiles.prompt).toBe(plain.prompt + block);
  expect(withFiles.visible).toBe(plain.visible + block);
  expect(withFiles.history).toEqual(plain.history);
});

test("the goal conversation and its records are the same with files as without", async () => {
  const thread: Discussion = { kind: "main", history: [{ role: "user", text: "Сделаем сайт" }, { role: "assistant", text: "Для кого?" }] };
  const plain = await turn(thread);
  const withFiles = await turn(thread, FILES);
  expect(withFiles.reply).toEqual(plain.reply);
  for (const line of withFiles.reply.next?.history ?? []) expect(line.text).not.toContain("[[hh-file:");
  // Inside the prompt the captain's words come without the files; they appear only once, at its end.
  expect(withFiles.prompt.indexOf("[[hh-file:")).toBe(plain.prompt.length + 2);
});
