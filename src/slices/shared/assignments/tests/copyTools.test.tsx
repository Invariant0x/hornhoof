import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { AssignmentsProps, Directory, WorkItem } from "@contract";
import View, { Panel, copyToolsLocked } from "../ui/web/view";
import { directoryIndex } from "../ui/web/model";

const team: Directory = {
  members: [
    { id: "cap", name: "Captain", kind: "human", role: "Owner" },
    { id: "dev", name: "Dev", kind: "agent", role: "Engineer" },
  ],
  subscriptions: [],
  machines: [],
};
const saved: WorkItem = {
  id: "t-dev",
  title: "Fix the footer",
  detail: "Overlaps on mobile",
  ownerIds: ["dev"],
  status: "active",
  repository: { departmentId: "web", repositoryId: "site" },
};
const plain: WorkItem = { ...saved, id: "t-plain", title: "Write notes", repository: undefined };
type Tools = NonNullable<AssignmentsProps["copyTools"]>;

function panel(
  item: WorkItem,
  tools: Tools | undefined,
  options: { draft?: boolean; paused?: boolean; runningTask?: string; canWrite?: boolean } = {},
) {
  const { draft = false, paused = false, runningTask, canWrite = true } = options;
  return renderToStaticMarkup(
    <Panel
      item={item}
      today="2026-12-21"
      subgoals={[]}
      index={directoryIndex(team, [item])}
      directory={team}
      draft={draft}
      assignOnly={false}
      canWrite={canWrite}
      owner
      guided={false}
      paused={paused}
      runningTask={runningTask}
      close={() => undefined}
      save={() => undefined}
      accept={() => undefined}
      copyTools={tools}
    />,
  );
}

test("a saved task with a repository shows the host's copy tools for that very task, in its card", () => {
  const tools = vi.fn<Tools>(() => <section data-copy="yes">copy</section>);
  const html = panel(saved, tools);
  expect(tools).toHaveBeenCalledTimes(1);
  const [call] = tools.mock.calls;
  expect(call?.[0]).toBe(saved);
  expect(call?.[1]).toBe(false);
  // In the task's own card: one dialog, no second one.
  expect(html).toContain('data-copy="yes"');
  expect(html.match(/role="dialog"/g)).toHaveLength(1);
  expect(html.indexOf('data-copy="yes"')).toBeGreaterThan(html.indexOf("Fix the footer"));
});

test("the tools are locked while paused, while busy with this task, and without the right to write", () => {
  for (const [name, options] of [
    ["paused", { paused: true }],
    ["running this task", { runningTask: "t-dev" }],
    ["no right to write", { canWrite: false }],
  ] as const) {
    const tools = vi.fn<Tools>(() => null);
    panel(saved, tools, options);
    expect(tools.mock.calls.map((c) => c[1]), name).toEqual([true]);
  }
  // Another task running does not lock this one.
  const tools = vi.fn<Tools>(() => null);
  panel(saved, tools, { runningTask: "t-other" });
  expect(tools.mock.calls.map((c) => c[1])).toEqual([false]);
  // A save under way locks them too (the panel's own state, decided here).
  expect(copyToolsLocked({ paused: false, saving: true, running: false, canWrite: true })).toBe(true);
  expect(copyToolsLocked({ paused: true, saving: false, running: false, canWrite: true })).toBe(true);
  expect(copyToolsLocked({ paused: false, saving: false, running: true, canWrite: true })).toBe(true);
  expect(copyToolsLocked({ paused: false, saving: false, running: false, canWrite: false })).toBe(true);
  expect(copyToolsLocked({ paused: false, saving: false, running: false, canWrite: true })).toBe(false);
});

test("a new task, or one without a repository, has no copy tools", () => {
  const tools = vi.fn<Tools>(() => "copy");
  panel(saved, tools, { draft: true });
  panel(plain, tools);
  expect(tools).not.toHaveBeenCalled();
});

test("without the port nothing is drawn, and the board alone asks nothing", () => {
  expect(panel(saved, undefined)).toBe(panel(saved, () => null));
  const tools = vi.fn<Tools>(() => "copy");
  renderToStaticMarkup(<View directory={team} items={[saved]} onSave={async () => true} copyTools={tools} />);
  expect(tools).not.toHaveBeenCalled();
});
