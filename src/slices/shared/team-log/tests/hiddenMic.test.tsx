// F08: the host keeps a closed chat mounted (`visible={false}`). No recorder stays in it, so the microphone
// is released: a recorder that goes away frees the device (voice.test.ts).
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import TeamLog from "../ui/web";
import type { MediaPorts } from "../ui/web/attachments";
import { ChatStore } from "../ui/web/workChatState";
import { Dialog } from "../ui/web/WorkChatDialog";

// A server render runs no effects, so the meeting would never load: it starts as a loaded one with a participant.
vi.mock("react", async (original) => {
  const real = await original<typeof import("react")>();
  const member = { id: "mira", name: "Mira", role: "Member", source: "Claude", fingerprint: "1" };
  const useState = (first: unknown) =>
    real.useState(
      first && typeof first === "object" && "meeting" in first
        ? { ...first, loaded: true, meeting: { scope: "project", version: 1, members: [member], lines: [] } }
        : first,
    );
  return { ...real, useState };
});

const media: MediaPorts = { upload: vi.fn(), remove: vi.fn(), url: () => "" };
const microphone = (node: ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial="en">{node}</LocaleProvider>).includes('aria-label="Record a voice message"');

test("a hidden chat keeps no recorder in the open conversation", async () => {
  const store = new ChatStore({ load: async () => [], send: async () => [], paused: () => false, media: () => media });
  store.open("direct:mira");
  await new Promise((r) => setTimeout(r, 0));
  const dialog = (visible?: boolean) => (
    <Dialog
      open={{ kind: "direct", id: "mira" }}
      contacts={{ mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" } }}
      store={store}
      paused={false}
      groupPaused={false}
      visible={visible}
      onBack={() => {}}
      onTerminal={() => {}}
      onProfile={() => {}}
    />
  );
  expect(microphone(dialog())).toBe(true);
  expect(microphone(dialog(false))).toBe(false);
});

test("a hidden chat keeps no recorder in the meeting", () => {
  expect(microphone(<TeamLog media={media} />)).toBe(true);
  expect(microphone(<TeamLog media={media} visible={false} />)).toBe(false);
});
