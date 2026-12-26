import { expect, test, vi } from "vitest";
import { ReadMarks, mayMark } from "../ui/web/readMarks";
import type { Line } from "../ui/web/workChatState";

/** Real lines of a direct dialog, as WorkChat shows them: your letter and the agent's reply. */
const mine = (id: string): Line => ({ who: "me", body: "question", id });
const reply = (id?: string): Line => ({ who: "mira", body: "answer", id });
/** Agent replies with these ids. */
const lines = (...ids: Array<string | undefined>): Line[] => ids.map(reply);

function rig() {
  const report = vi.fn();
  return { marks: new ReadMarks(report), report };
}

test("a shown dialog is read up to its last line with an id, once", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", lines("1", "2", "3"));
  marks.shown("direct:mira", lines("1", "2", "3"));
  expect(report).toHaveBeenCalledTimes(1);
  expect(report).toHaveBeenCalledWith("mira", "3");
});

test("a line that arrives later moves the mark to it; a line without an id does not move it", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", lines("1", "2"));
  marks.shown("direct:mira", lines("1", "2", undefined));
  marks.shown("direct:mira", lines("1", "2", undefined, "4"));
  expect(report.mock.calls).toEqual([
    ["mira", "2"],
    ["mira", "4"],
  ]);
});

test("the mark never goes back: a reload that ends at an older line reports nothing", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", lines("1", "2", "3"));
  marks.shown("direct:mira", lines("1", "2"));
  expect(report).toHaveBeenCalledTimes(1);
});

test("a dialog without any id, or still empty, is not marked", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", []);
  marks.shown("direct:mira", lines(undefined, undefined));
  expect(report).not.toHaveBeenCalled();
});

test("showing one dialog never marks a neighbour", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", lines("1"));
  marks.shown("direct:ada", lines("7"));
  expect(report.mock.calls).toEqual([
    ["mira", "1"],
    ["ada", "7"],
  ]);
});

test("a group is reported under its own key, up to the last line of another", () => {
  const { marks, report } = rig();
  marks.shown("group:ops", [...lines("g-1", "g-2"), mine("g-3")]);
  expect(report.mock.calls).toEqual([["group:ops", "g-2"]]);
});

test("only a dialog really on screen counts: the page visible and the end of the feed in view", () => {
  expect(mayMark({ pageVisible: true, endInView: true })).toBe(true);
  expect(mayMark({ pageVisible: false, endInView: true })).toBe(false);
  expect(mayMark({ pageVisible: true, endInView: false })).toBe(false);
});

test("the mark is the last shown agent reply: your own letter, or a letter still without an answer, is never sent", () => {
  const { marks, report } = rig();
  const shown = [mine("L1"), reply("L1"), mine("L2")];
  marks.shown("direct:mira", shown);
  expect(report.mock.calls).toEqual([["mira", "L1"]]);
  marks.shown("direct:mira", [...shown, reply("L2")]);
  expect(report.mock.calls).toEqual([
    ["mira", "L1"],
    ["mira", "L2"],
  ]);
});

test("a dialog of only your own letters is not marked", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", [mine("L1")]);
  expect(report).not.toHaveBeenCalled();
});

test("one reply to a batch carries the id inbox gave it (the batch's first letter), and is sent as it is", () => {
  const { marks, report } = rig();
  marks.shown("direct:mira", [mine("L1"), mine("L2"), reply("L1")]);
  expect(report.mock.calls).toEqual([["mira", "L1"]]);
});

test("a mark lost on the way is sent again when the same lines are next on screen", async () => {
  const { marks, report } = rig();
  report.mockResolvedValueOnce(false).mockResolvedValue(true);
  for (let look = 0; look < 3; look++) {
    marks.shown("direct:mira", lines("1", "2"));
    await new Promise((r) => setTimeout(r, 0));
  }
  expect(report.mock.calls).toEqual([["mira", "2"], ["mira", "2"]]);
});
