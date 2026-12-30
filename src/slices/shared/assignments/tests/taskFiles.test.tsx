import { isValidElement, type ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { Button, Notice } from "#controls";
import TaskFiles from "../ui/web/TaskFiles";

// No DOM here: the block is called as a function, its state is kept between calls, an effect runs when its deps change.
const hooks = vi.hoisted(() => ({ cells: [] as unknown[], at: 0 }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => {
    const at = hooks.at++;
    if (!(at in hooks.cells)) hooks.cells[at] = initial;
    const set = (next: unknown) => {
      hooks.cells[at] = typeof next === "function" ? next(hooks.cells[at]) : next;
    };
    return [hooks.cells[at], set];
  },
  useRef: (current: unknown) => ({ current }),
  useEffect: (run: () => void, deps: unknown[]) => {
    const at = hooks.at++;
    if (hooks.cells[at] === String(deps)) return;
    hooks.cells[at] = String(deps);
    run();
  },
}));
vi.mock("#locale", async (original) => ({
  ...(await original<typeof import("#locale")>()),
  useCopy: (words: { en: unknown }) => words.en,
}));

type Props = { children?: ReactNode; onChange?: (e: unknown) => Promise<void> };
function every(node: ReactNode, type: unknown): Props[] {
  if (Array.isArray(node)) return node.flatMap((child) => every(child, type));
  if (!isValidElement<Props>(node)) return [];
  return [...(node.type === type ? [node.props] : []), ...every(node.props.children, type)];
}
const shown = () => {
  hooks.at = 0;
  return TaskFiles({ taskId: "t1", canAttach: true });
};
const settle = () => new Promise((done) => setTimeout(done));

afterEach(() => {
  vi.unstubAllGlobals();
});

test("files that were refused are all named, and the block stays when the list cannot be read again", async () => {
  let online = true;
  vi.stubGlobal("fetch", async () => {
    if (!online) throw new TypeError("offline");
    return Response.json({ files: [] });
  });
  shown();
  await settle();
  online = false;
  const picked = { target: { files: [new File(["a"], "a.txt"), new File(["b"], "b.txt")], value: "x" } };
  await every(shown(), "input")[0]!.onChange!(picked);
  shown();
  await settle();
  const block = shown();
  expect(every(block, Button)).toHaveLength(1);
  const said = String(every(block, Notice)[0]!.children);
  expect(said).toContain("a.txt: ");
  expect(said).toContain("b.txt: ");
});
