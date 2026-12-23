import { expect, it } from "vitest";
import { ViewCalls } from "../api";
import { viewActions, type ActionState } from "./viewActions";

type Answer = { revision: number; paused?: boolean; items: string[] };

function view(answers: (Answer | Error)[], failed = "Failed") {
  const seen: string[] = [];
  const state: ActionState = {
    revision: (v) => seen.push(`revision:${v}`),
    paused: (v) => seen.push(`paused:${v}`),
    error: (text) => seen.push(`error:${text}`),
    busy: (on) => seen.push(`busy:${on}`),
  };
  const calls = new ViewCalls();
  const fetch = async (): Promise<Answer> => {
    const next = answers.shift() ?? new Error("no answer");
    if (next instanceof Error) throw next;
    return next;
  };
  const show = (answer: Answer) => seen.push(`show:${answer.items.join(",")}`);
  const { load, runAction } = viewActions(calls, state, { fetch, show }, failed);
  return { seen, calls, load, runAction };
}

it("a read shows the revision, the pause and the view's own data; a failed read shows its message", async () => {
  const v = view([{ revision: 3, items: ["a"] }, new Error("down")]);
  const close = v.calls.open(v.load);
  await Promise.resolve();
  await v.load();
  expect(v.seen).toEqual(["revision:3", "paused:false", "show:a", "error:down"]);
  close();
});

it("an action is busy, clears the last failure, and on failure shows it and reads the state again before ending", async () => {
  const v = view([{ revision: 1, items: [] }, { revision: 2, paused: true, items: ["b"] }]);
  v.calls.open(async () => undefined);
  await v.load();
  v.seen.length = 0;
  await v.runAction(() => Promise.reject("not an Error"));
  expect(v.seen).toEqual(["busy:true", "error:", "error:Failed", "revision:2", "paused:true", "show:b", "busy:false"]);
  v.seen.length = 0;
  await v.runAction(async () => undefined);
  expect(v.seen).toEqual(["busy:true", "error:", "busy:false"]);
});

it("a replaced action and anything after the view goes report nothing", async () => {
  const v = view([]);
  const close = v.calls.open(async () => undefined);
  let release: (error: Error) => void = () => undefined;
  const first = v.runAction(
    (signal) =>
      new Promise<void>((_, reject) => {
        release = reject;
        expect(signal.aborted).toBe(false);
      }),
  );
  const second = v.runAction(async () => undefined);
  release(new Error("aborted"));
  await Promise.all([first, second]);
  expect(v.seen).toEqual(["busy:true", "error:", "busy:true", "error:", "busy:false"]);

  v.seen.length = 0;
  let late: (error: Error) => void = () => undefined;
  const pending = v.runAction(() => new Promise<void>((_, reject) => (late = reject)));
  close();
  late(new Error("after close"));
  await pending;
  await v.load();
  expect(v.seen).toEqual(["busy:true", "error:"]);
});
