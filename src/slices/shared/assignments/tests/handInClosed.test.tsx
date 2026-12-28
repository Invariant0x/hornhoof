import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, test, vi } from "vitest";
import type { HandIn, WorkItem } from "@contract";
import { HandInStatus } from "../ui/web/handIn";
import View from "../ui/web/view";
import { deferred } from "./support";

// There is no browser here: the effects are kept, so a closed card or board is their cleanups run by hand.
const drawn = vi.hoisted(() => ({ effects: [] as (() => unknown)[], press: () => {} }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useEffect: (effect: () => unknown) => void drawn.effects.push(effect),
}));
vi.mock("#controls", async (original) => {
  const real = await original<typeof import("#controls")>();
  return {
    ...real,
    Button: (props: ComponentProps<typeof real.Button>) => {
      if (JSON.stringify(props.children).includes("Retry hand-in")) drawn.press = props.onClick as () => void;
      return <real.Button {...props} />;
    },
  };
});
beforeEach(() => (drawn.effects = []));

const task: WorkItem = {
  id: "t1",
  title: "Fix the footer",
  detail: "",
  ownerIds: ["dev"],
  status: "active",
  output: { text: "Patched", agentId: "dev", at: 1000 },
  handIn: { outcome: "refused", reason: "storage" },
};
const taken: HandIn = { outcome: "taken", commit: "c2" };
const close = () => {
  for (const effect of drawn.effects) {
    try {
      (effect() as (() => void) | undefined)?.();
    } catch {
      // An effect that needs a browser has nothing to clean up here.
    }
  }
};

test("work handed in after its card was closed is written into the task", async () => {
  const answer = deferred<HandIn>();
  const apply = vi.fn(async () => true);
  renderToStaticMarkup(<HandInStatus item={task} retry={{ ask: () => answer.promise, apply }} locked={false} />);
  drawn.press();
  close();
  answer.resolve(taken);
  await vi.waitFor(() => expect(apply).toHaveBeenCalledWith(task, taken));
});

test("a closed board writes nothing: its tasks may be old", async () => {
  for (const closed of [false, true]) {
    drawn.effects = [];
    const answer = deferred<HandIn>();
    const onSave = vi.fn(async () => true);
    renderToStaticMarkup(<View items={[task]} openId="t1" onSave={onSave} retryHandIn={() => answer.promise} />);
    drawn.press();
    if (closed) close();
    answer.resolve(taken);
    await new Promise((done) => setTimeout(done, 5));
    expect(onSave.mock.calls).toEqual(closed ? [] : [[[{ ...task, handIn: taken }]]]);
  }
});
