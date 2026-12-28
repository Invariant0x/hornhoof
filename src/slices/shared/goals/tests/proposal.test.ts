import { expect, test, vi } from "vitest";
import type { Board } from "../ui/web/display";
import type { Goal } from "../ui/web/model";
import { useBoardProposal } from "../ui/web/proposal";

// No DOM here: the hook is called as a function, its state and its ref are kept between calls.
const hooks = vi.hoisted(() => ({ state: undefined as unknown, ref: { current: undefined as unknown } }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: () => [hooks.state, (next: unknown) => (hooks.state = next)],
  useRef: () => hooks.ref,
}));

const goal: Goal = {
  title: "Launch",
  members: [],
  tasks: [{ id: "one", title: "Draft", detail: "", ownerIds: ["a"], status: "active" }],
};
const written: Board = {
  v: 2,
  label: "Mission",
  glyph: "flag",
  blocks: [{ id: "work", title: "Tasks", kind: "progress", source: "tasks" }],
};
/** The same board as the server returns it: its keys in alphabetical order. */
const returned: Board = {
  blocks: [{ id: "work", kind: "progress", source: "tasks", title: "Tasks" }],
  glyph: "flag",
  label: "Mission",
  v: 2,
};

test("a proposal outlives the reread of the accepted board and falls with a changed one", async () => {
  const draft = (current: Board) => useBoardProposal(goal, current, "officer").draft;
  const next = { ...written, label: "Flight" };
  const reply = JSON.stringify({ answer: "Apply it?", board: next });
  await useBoardProposal(goal, written, "officer").discuss(async () => reply, "invalid");
  expect(draft(written)).toEqual(next);
  expect(draft(returned)).toEqual(next);
  expect(draft({ ...returned, label: "Another" })).toBeUndefined();
});

test("a module beside a board outlives a goal changed while the answer was waited for", async () => {
  const module = '{"action":"project_tool","name":"Digest"}';
  const reply = `${module}\n${JSON.stringify({ action: "board", answer: "Apply it?", board: written })}`;
  const said = await useBoardProposal(goal, written, "officer").discuss(async () => {
    useBoardProposal(goal, { ...written, label: "Another" }, "officer");
    return reply;
  }, "invalid");
  expect(said).toBe(`${module}\n\ninvalid`);
});
