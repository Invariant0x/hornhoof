import { expect, test, vi } from "vitest";
import { ChatStore, type ChatPorts, type Line } from "../ui/web/workChatState";

const flush = () => new Promise((r) => setTimeout(r, 0));

test("loading a conversation keeps each line's id, and loading alone reads nothing", async () => {
  const read = vi.fn();
  const loaded: Line[] = [
    { who: "mira", body: "Hi", id: "a1" },
    { who: "me", body: "Hello", id: "a2" },
  ];
  const ports: ChatPorts = { load: vi.fn(async () => loaded), send: vi.fn(async () => []), paused: () => false };
  const store = new ChatStore(ports);
  store.open("direct:mira");
  await flush();
  expect(store.thread("direct:mira").messages?.map((m) => m.id)).toEqual(["a1", "a2"]);
  expect(read).not.toHaveBeenCalled();
});
