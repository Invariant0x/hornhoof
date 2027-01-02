// The work chat as a test renders it: one first officer, open, every host callback a plain stand-in (a test that
// watches a callback passes its own spy). Not a test file itself, so it imports nothing from the test runner.
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider, type Language } from "#locale";
import { WorkChat, type WorkChatProps } from "../ui/web";
import type { Messages } from "../ui/web/workChatState";

const nothing = () => undefined;

export function workChatProps(over: Partial<WorkChatProps> = {}): WorkChatProps {
  return {
    contacts: { mira: { name: "Mira", role: "First officer", online: true, subscription: "Codex" } },
    selectedId: "mira",
    onSelectThread: nothing,
    paused: false,
    groupPaused: false,
    onTerminal: nothing,
    onProfile: nothing,
    onConnect: nothing,
    loadConversation: async (): Promise<Messages> => [],
    loadGroup: async () => [],
    onSendGroup: async () => ({ id: "l1", at: 1 }),
    onSend: async () => ({ id: "l1", at: 1 }),
    ...over,
  };
}

/** The chat's markup in the given interface language, as the server renders it. */
export const workChatHtml = (p: WorkChatProps, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <WorkChat {...p} />
    </LocaleProvider>,
  );
