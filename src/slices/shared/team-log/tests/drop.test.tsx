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

test("a file dropped into an empty field is not sent; text typed during the upload goes with it in one letter", async () => {
  const uploaded = deferred<MediaFile>();
  const media: MediaPorts = { upload: vi.fn(() => uploaded.promise), remove: vi.fn(async () => undefined), url: () => "", maxBytes: 10 };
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

  let shown: ReactElement<{ onDrop: (e: DragEvent) => unknown }> | undefined;
  const nothing = () => undefined;
  const Shown = () => {
    shown = Dialog({
      open: { kind: "direct", id: "mira" },
      contacts: { mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" } },
      store,
      paused: false,
      onBack: nothing,
      onTerminal: nothing,
      onProfile: nothing,
      onMeeting: nothing,
    }) as typeof shown;
    return null;
  };
  renderToStaticMarkup(<LocaleProvider initial="en"><Shown /></LocaleProvider>);
  const files = [new File(["cat"], "cat.png", { type: "image/png" })];
  const dropped = shown?.props.onDrop({ preventDefault: nothing, dataTransfer: { files } } as unknown as DragEvent);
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
