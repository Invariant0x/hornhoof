import { describe, expect, it, vi } from "vitest";
import type { WorkItem } from "@contract";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { teamReviews } from "../../slices/shared/assignments/ui/web";
import { useReviewHost } from "./reviewLetter";
import previewSrc from "./preview.tsx?raw";

// F91: the host's review wiring: the reviews of the held tasks and what Assignments is given to run one.
function hostOf(deps: Parameters<typeof useReviewHost>[0]) {
  let host: ReturnType<typeof useReviewHost> | undefined;
  function Probe() {
    host = useReviewHost(deps);
    return null;
  }
  renderToStaticMarkup(createElement(Probe));
  if (!host) throw Error("the hook did not run");
  return host;
}

describe("F91 host: the review wiring", () => {
  it("useReviewHost: the reviews of the held tasks and Assignments' execution props", () => {
    const run = vi.fn<Parameters<typeof useReviewHost>[0]["execution"]["run"]>();
    const meet = vi.fn<(ids: readonly string[] | undefined, options: { task: WorkItem }) => void>();
    const deps = { items: [], execution: { run }, meet };
    const host = hostOf({ ...deps, canLink: true });
    expect(host.reviews).toEqual(teamReviews([]));
    expect(host.assignments).toMatchObject({ onRun: run, onReturn: run });
    const task: WorkItem = { id: "t1", title: "Tests", detail: "", ownerIds: ["kai"], status: "active" };
    if (!host.assignments.onMeeting) throw Error("a linked host offers the task's meeting");
    host.assignments.onMeeting(task);
    expect(meet).toHaveBeenCalledWith(["kai"], { task });
    expect(hostOf({ ...deps, canLink: false }).assignments).toMatchObject({ onRun: undefined, onReturn: undefined, onMeeting: undefined });
  });

  it("the host takes the reviews and the run props from useReviewHost; Preview keeps no review state", () => {
    expect(previewSrc).toMatch(/const review = useReviewHost\(\{[^}]*execution, canLink, meet: openMeeting/);
    const bridge = previewSrc.slice(previewSrc.indexOf("<Bridge"), previewSrc.indexOf("onExit=", previewSrc.indexOf("<Bridge")));
    expect(bridge).toContain("teamReviews={review.reviews}");
    expect(previewSrc).toMatch(/<Assignments[\s\S]*?\{\.\.\.review\.assignments\}/);
    expect(previewSrc).not.toContain("directoryRef");
    expect(previewSrc).not.toContain("openTaskMeeting");
  });
});
