import { renderToStaticMarkup } from "react-dom/server";
import type { WorkItem } from "@contract";
import { expect, test, vi } from "vitest";
import { directoryIndex } from "../ui/web/model";
import { Panel } from "../ui/web/view";

// The block itself shows nothing before its files are read.
vi.mock("../ui/web/TaskFiles", () => ({ default: (p: { canAttach: boolean }) => <i>{p.canAttach ? "may attach" : ""}</i> }));

const task: WorkItem = { id: "t1", title: "Report", detail: "", status: "active", ownerIds: ["olga"] };

test("whoever does a task may put a file on it, another member may not", () => {
  const card = (viewer: string, canWrite = true) =>
    renderToStaticMarkup(
      <Panel
        item={task}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex({ members: [], subscriptions: [], machines: [] }, [task])}
        draft={false}
        assignOnly={false}
        canWrite={canWrite}
        owner={false}
        viewer={viewer}
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
      />,
    ).includes("may attach");
  expect(card("olga")).toBe(true);
  expect(card("olga", false)).toBe(false);
  expect(card("boris")).toBe(false);
});
