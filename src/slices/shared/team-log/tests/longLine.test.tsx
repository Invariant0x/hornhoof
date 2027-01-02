// A long answer is folded until the person asks for all of it.
import { act, Children, isValidElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { Dialog } from "../ui/web/WorkChatDialog";
import { ChatStore, type Line } from "../ui/web/workChatState";

type BubbleView = { text: string; unfold?: () => void };
type ChildProps = { text?: string; onClick?: () => void; "data-unfold"?: boolean };
let bubbles: BubbleView[] | undefined;

vi.mock("#controls", async (original) => {
  const real = await original<typeof import("#controls")>();
  const CutFrame = (props: Parameters<typeof real.CutFrame>[0]) => {
    if (!bubbles) return real.CutFrame(props);
    const items = Children.toArray(props.children).filter((c) => isValidElement<ChildProps>(c));
    const text = items.find((c) => c.type === real.Markdown)?.props.text;
    const unfold = items.find((c) => "data-unfold" in c.props)?.props.onClick;
    if (text !== undefined) bubbles.push({ text, unfold });
    return null;
  };
  return { ...real, CutFrame };
});

const flush = () => new Promise((r) => setTimeout(r, 0));
const none = () => undefined;
const contacts = { mira: { name: "Mira", role: "Officer", online: true, subscription: "Codex" } };

test("a long line is folded with a way to open it", async () => {
  const body = "a".repeat(4000) + "THE END";
  const store = new ChatStore({ load: async () => [{ who: "mira", body }], send: async () => ({ id: "l1", at: 1 }), paused: () => false });
  store.open("direct:mira");
  await flush();
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Dialog
        open={{ kind: "direct", id: "mira" }}
        contacts={contacts}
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

test("an unfolded line stays unfolded when a new message shifts the loaded window", async () => {
  const line = (id: string, body: string): Line => ({ who: "mira", id, body });
  let server = [line("l1", "short"), line("l2", "a".repeat(4000) + "END2"), line("l3", "b".repeat(4000) + "END3")];
  const store = new ChatStore({ load: async () => [...server], send: async () => ({ id: "l5", at: 5 }), paused: () => false });
  store.open("direct:mira");
  await flush();

  vi.stubGlobal("window", { HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const element = (name: string): object => ({
    nodeType: 1, nodeName: name.toUpperCase(), tagName: name.toUpperCase(), style: {},
    namespaceURI: "http://www.w3.org/1999/xhtml", ownerDocument: document,
    appendChild() {}, insertBefore() {}, removeChild() {}, setAttribute() {}, removeAttribute() {}, addEventListener() {},
  });
  const document = {
    nodeType: 9, addEventListener() {}, createElement: element,
    createElementNS: (_: string, name: string) => element(name), createTextNode: () => ({ nodeType: 3 }),
  };
  const root = createRoot(element("div") as Element);
  const draw = () => (
    <Dialog closed open={{ kind: "direct", id: "mira" }} contacts={contacts} store={store} paused={false} groupPaused={false} onBack={none} onProfile={none} />
  );
  const render = async () => {
    bubbles = [];
    await act(async () => root.render(draw()));
    return bubbles;
  };
  try {
    const first = await render();
    await act(async () => first.find((b) => b.unfold)!.unfold!());
    const unfolded = await render();
    expect([unfolded[1]?.text.endsWith("END2"), unfolded[2]?.text.endsWith("END3")]).toEqual([true, false]);

    server = [...server.slice(1), line("l4", "newest")];
    await store.load("direct:mira");
    const shifted = await render();
    expect([shifted[0]?.text.endsWith("END2"), shifted[1]?.text.endsWith("END3")]).toEqual([true, false]);
  } finally {
    bubbles = undefined;
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
  }
});
