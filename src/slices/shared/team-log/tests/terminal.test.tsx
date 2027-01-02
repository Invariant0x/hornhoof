// F08 · to the terminal and back. The terminal button of a personal dialog opens the terminal of that very agent.
// The host keeps the chat mounted (hidden) while the terminal is shown, so the store and the draft stay; a store
// of another account never gets them. Nothing is sent on the way.
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { Dialog } from "../ui/web/WorkChatDialog";
import { hostPorts } from "../ui/web/workChatPorts";
import { ChatStore } from "../ui/web/workChatState";
import { forgetButtons, press } from "./clickable";
import { workChatProps } from "./workChatRender";

vi.mock("#controls", async (original) => (await import("./clickable")).withClickable(await original<typeof import("#controls")>()));
afterEach(forgetButtons);

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const mira = { kind: "direct", id: "mira" } as const;

async function dialogOf(p: ReturnType<typeof workChatProps>, store = new ChatStore(hostPorts(() => p))) {
  store.open("direct:mira");
  await flush();
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Dialog {...p} open={mira} store={store} onBack={vi.fn()} />
    </LocaleProvider>,
  );
  return { html, store };
}

test("R6: Terminal in a personal dialog opens the terminal of the same agent", async () => {
  const onTerminal = vi.fn();
  await dialogOf(workChatProps({ onTerminal, selected: mira }));
  press("Terminal");
  expect(onTerminal).toHaveBeenCalledTimes(1);
  expect(onTerminal).toHaveBeenCalledWith("mira");
});

test("R6: the dialog mounted again over the same store has its draft, and nothing was sent", async () => {
  // The host keeps the chat mounted and only hides it for the terminal; a chat that is mounted anew
  // gets its dialog from the same store, as WorkChat holds it in state.
  const onSend = vi.fn(async () => ({ id: "l1", at: 1 }));
  const p = workChatProps({ onSend, selected: mira });
  const left = await dialogOf(p);
  left.store.draft("direct:mira", "half a thought");
  const back = await dialogOf(p, left.store);
  expect(back.store.thread("direct:mira").draft).toBe("half a thought");
  expect(back.html).toContain("half a thought");
  expect(onSend).not.toHaveBeenCalled();
});

test("R6: another store (another account or link) does not get the draft of the first", async () => {
  const p = workChatProps({ selected: mira });
  const first = await dialogOf(p);
  first.store.draft("direct:mira", "private words");
  const other = await dialogOf(p);
  expect(other.store.thread("direct:mira").draft).toBe("");
  expect(other.html).not.toContain("private words");
});

test("R6: a draft that was sent is not brought back", async () => {
  const onSend = vi.fn(async () => ({ id: "l1", at: 1 }));
  const p = workChatProps({ onSend, selected: mira });
  const first = await dialogOf(p);
  first.store.draft("direct:mira", "to be sent");
  expect(await first.store.send("direct:mira")).toBe(true);
  expect(onSend).toHaveBeenCalledTimes(1);
  const again = await dialogOf(p, first.store);
  expect(again.store.thread("direct:mira").draft).toBe("");
});
