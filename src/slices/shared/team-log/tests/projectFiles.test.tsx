// F08/F93 · a file the project already has is attached from the clip or by pasting its address. It becomes an
// ordinary attachment of the conversation it was asked for.
import type { ClipboardEvent, ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import { ProjectList } from "../ui/web/AttachDialog";
import type { MediaFile, MediaPorts, ProjectFile } from "../ui/web/attachments";
import { mediaCopy } from "../ui/web/mediaCopy";
import { Tray, pasteLink } from "../ui/web/WorkChatMedia";
import { ChatStore } from "../ui/web/workChatState";
import { forgetButtons, press } from "./clickable";
import { deferred } from "./deferred";

vi.mock("#controls", async (original) => (await import("./clickable")).withClickable(await original<typeof import("#controls")>()));
afterEach(forgetButtons);

const source = { thread: "direct:ada", id: "a".repeat(32) };
const ADDRESS = "/api/shared/message-media/direct%3Aada/media/" + source.id;
const taken: MediaFile = { id: "b".repeat(32), name: "plan.pdf", type: "application/pdf", size: 2048 };

function setup(over: Partial<MediaPorts> = {}) {
  const media: MediaPorts = {
    upload: vi.fn(),
    remove: vi.fn(async () => undefined),
    url: (thread, id) => thread + "/" + id,
    files: vi.fn(async () => []),
    take: vi.fn(async () => taken),
    link: (text) => (text === ADDRESS ? source : undefined),
    ...over,
  };
  const store = new ChatStore({ load: async () => [], send: async () => ({ id: "l1", at: 1 }), paused: () => false, media: () => media });
  return { media, store };
}

const pasted = (text: string) => {
  const preventDefault = vi.fn();
  const event = { clipboardData: { getData: () => text }, preventDefault };
  return { event: event as unknown as ClipboardEvent<HTMLTextAreaElement>, preventDefault };
};

const show = (node: ReactElement, language: Language = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);
const ready = (store: ChatStore, id: string) => store.thread(id).files.flatMap((f) => (f.state === "ready" && f.file ? [f.file] : []));

test("a file picked in the project is an ordinary chip of this conversation and goes with the letter", async () => {
  const { media, store } = setup();
  await store.open("group:ops");
  await store.take("group:ops", source, { name: "plan.pdf", size: 2048 });
  expect(media.take).toHaveBeenCalledWith("group:ops", source, expect.any(AbortSignal));
  expect(media.upload).not.toHaveBeenCalled();
  expect(ready(store, "group:ops")).toEqual([taken]);
  store.detach("group:ops", store.thread("group:ops").files[0]!.key);
  expect(media.remove).toHaveBeenCalledWith("group:ops", taken.id);
});

test("the pasted address of a file is attached and not typed; other text is pasted as usual", async () => {
  const answer = deferred<MediaFile>();
  const { store } = setup({ take: vi.fn(() => answer.promise) });
  store.draft("direct:mira", "look");

  const words = pasted("see " + ADDRESS);
  pasteLink(store, "direct:mira")(words.event);
  expect(words.preventDefault).not.toHaveBeenCalled();
  expect(store.thread("direct:mira").files).toEqual([]);

  const link = pasted(ADDRESS);
  pasteLink(store, "direct:mira")(link.event);
  expect(link.preventDefault).toHaveBeenCalled();
  // The name is not known before the server answers.
  expect(show(<Tray id="direct:mira" store={store} />)).toContain(mediaCopy.en.projectFile);
  answer.resolve(taken);
  await vi.waitFor(() => expect(ready(store, "direct:mira")).toEqual([taken]));
  expect(store.thread("direct:mira").files[0]).toMatchObject({ name: "plan.pdf", size: 2048 });
  expect(store.thread("direct:mira").draft).toBe("look");
});

test("a file that cannot be taken leaves a chip with the reason and the typed text", async () => {
  const refusal = Object.assign(new Error("no"), { code: "media_not_found" });
  const { store } = setup({ take: vi.fn(async () => Promise.reject(refusal)) });
  store.draft("direct:mira", "look");
  expect(store.takeLink("direct:mira", ADDRESS)).toBe(true);
  await vi.waitFor(() => expect(store.thread("direct:mira").files[0]?.state).toBe("failed"));
  expect(store.thread("direct:mira").draft).toBe("look");
  expect(show(<Tray id="direct:mira" store={store} />, "ru")).toContain(mediaCopy.ru.refused("media_not_found"));
  expect(mediaCopy.ru.refused("media_not_found")).not.toBe(mediaCopy.ru.refused(""));
});

test("the answer stays in the conversation it was asked for, and a removed chip leaves no draft behind", async () => {
  const answers = [deferred<MediaFile>(), deferred<MediaFile>()];
  let asked = 0;
  const { media, store } = setup({ take: vi.fn(() => answers[asked++]!.promise) });
  const first = store.take("meeting:project", source);
  await store.open("direct:mira");
  answers[0]!.resolve(taken);
  await first;
  expect(ready(store, "meeting:project")).toEqual([taken]);
  expect(ready(store, "direct:mira")).toEqual([]);

  const second = store.take("direct:mira", source);
  store.detach("direct:mira", store.thread("direct:mira").files[0]!.key);
  answers[1]!.resolve(taken);
  await second;
  expect(store.thread("direct:mira").files).toEqual([]);
  expect(media.remove).toHaveBeenCalledWith("direct:mira", taken.id);
});

test("without the ports, or with four files already, the address is ordinary text", async () => {
  const bare = setup({ files: undefined, take: undefined, link: undefined });
  expect(bare.store.takeLink("direct:mira", ADDRESS)).toBe(false);
  expect(bare.store.library("direct:mira")).toBeUndefined();
  const { store } = setup();
  expect(store.library("direct:mira")).toBeDefined();
  for (let n = 0; n < 4; n += 1) await store.take("direct:mira", source);
  expect(store.takeLink("direct:mira", ADDRESS)).toBe(false);
  expect(store.thread("direct:mira").files).toHaveLength(4);
});

test.each(["en", "ru", "pt-BR"] as const)("the project list in %s: loading, empty, failed and files", (language) => {
  const t = mediaCopy[language];
  const onPick = vi.fn();
  const onRetry = vi.fn();
  const list = (files: readonly ProjectFile[] | "failed" | undefined) =>
    show(<ProjectList files={files} onPick={onPick} onRetry={onRetry} />, language);
  expect(list(undefined)).toContain(t.loading);
  expect(list([])).toContain(t.noFiles);
  const failed = list("failed");
  expect(failed).toContain(t.listFailed);
  expect(failed).toContain(">" + t.retry + "</button>");
  press("retry");
  expect(onRetry).toHaveBeenCalled();
  const file: ProjectFile = { ...taken, thread: source.thread, atMs: Date.UTC(2026, 11, 21, 12) };
  const shown = list([file]);
  expect(shown).toContain("plan.pdf");
  expect(shown).toContain(t.size(2048));
  expect(shown).toContain(t.date(file.atMs));
  press("plan.pdf, " + t.size(2048) + ", " + t.date(file.atMs));
  expect(onPick).toHaveBeenCalledWith(file);
});
