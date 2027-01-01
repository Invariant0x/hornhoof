// A long answer is folded until the person asks for all of it.
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import { Dialog } from "../ui/web/WorkChatDialog";
import { ChatStore } from "../ui/web/workChatState";

const flush = () => new Promise((r) => setTimeout(r, 0));
const none = () => undefined;

test("a long line is folded with a way to open it", async () => {
  const body = "a".repeat(4000) + "THE END";
  const store = new ChatStore({ load: async () => [{ who: "mira", body }], send: async () => ({ id: "l1", at: 1 }), paused: () => false });
  store.open("direct:mira");
  await flush();
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Dialog
        open={{ kind: "direct", id: "mira" }}
        contacts={{ mira: { name: "Mira", role: "Officer", online: true, subscription: "Codex" } }}
        store={store}
        paused={false}
        groupPaused={false}
        onBack={none}
        onTerminal={none}
        onProfile={none}
      />
    </LocaleProvider>,
  );
  expect(html).not.toContain("THE END");
  expect(html).toContain("Show in full");
});
