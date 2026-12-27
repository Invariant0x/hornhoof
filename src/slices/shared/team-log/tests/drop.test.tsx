// A file dropped into the chat joins the letter and waits: only Enter or the button sends.
import type { DragEvent, ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { marker, type MediaFile, type MediaPorts } from "../ui/web/attachments";
import { Dialog } from "../ui/web/WorkChatDialog";
import { ChatStore, type ChatPorts, type Line } from "../ui/web/workChatState";
import { deferred } from "./deferred";

const flush = () => new Promise((r) => setTimeout(r, 0));
const ref: MediaFile = { id: "1".repeat(32), name: "cat.png", type: "image/png", size: 3 };

const nothing = () => undefined;

/** The dialog with Mira over this store, as the browser drops something into it. */
function dropInto(store: ChatStore) {
  let shown: ReactElement<{ onDrop: (e: DragEvent) => unknown }> | undefined;
  const Shown = () => {
    shown = Dialog({
      open: { kind: "direct", id: "mira" },
      contacts: { mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" } },
      store,
      paused: false,
      groupPaused: false,
      onBack: nothing,
      onTerminal: nothing,
      onProfile: nothing,
    }) as typeof shown;
    return null;
  };
  renderToStaticMarkup(<LocaleProvider initial="en"><Shown /></LocaleProvider>);
  return (files: File[], preventDefault = nothing) =>
    shown!.props.onDrop({ preventDefault, dataTransfer: { files } } as unknown as DragEvent);
}

test("words dragged into the field are left to the browser, a file is not", () => {
  const drop = dropInto(new ChatStore({ load: async () => [], send: async () => [], paused: () => false }));
  const taken = vi.fn();
  drop([], taken);
  expect(taken).not.toHaveBeenCalled();
  drop([new File(["cat"], "cat.png")], taken);
  expect(taken).toHaveBeenCalledTimes(1);
});

test("a file dropped into an empty field is not sent; text typed during the upload goes with it in one letter", async () => {
  const uploaded = deferred<MediaFile>();
  const media: MediaPorts = { upload: vi.fn(() => uploaded.promise), remove: vi.fn(async () => undefined), url: () => "" };
  const chat: ChatPorts = {
    load: async (): Promise<Line[]> => [],
    send: vi.fn(async (): Promise<Line[]> => []),
    paused: () => false,
    media: () => media,
  };
  const store = new ChatStore(chat);
  const id = "direct:mira";
  store.open(id);
  await flush();

  const files = [new File(["cat"], "cat.png", { type: "image/png" })];
  const dropped = dropInto(store)(files);
  store.draft(id, "look");
  expect(store.canSend(id), "Enter waits for the upload").toBe(false);
  store.draft(id, "");
  uploaded.resolve(ref);
  await dropped;
  await flush();
  expect(chat.send).not.toHaveBeenCalled();

  store.draft(id, "look");
  await store.send(id);
  expect(chat.send).toHaveBeenCalledTimes(1);
  expect(chat.send).toHaveBeenCalledWith(id, "look\n" + marker(ref), [], expect.any(String), expect.any(Function));
});
