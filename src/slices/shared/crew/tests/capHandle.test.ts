import { expect, test } from "vitest";
import { capStep, idleHandle, shownCap, type CapEvent, type CapHandle } from "../ui/web/capHandle";

/** Runs the events in turn; `saved`: every value the handle asked to write. */
function run(events: CapEvent[], from: CapHandle = idleHandle) {
  let handle = from;
  let timer = false;
  const saved: number[] = [];
  for (const event of events) {
    const step = capStep(handle, event);
    handle = step.handle;
    if (step.timer) timer = step.timer === "start";
    if (step.save !== undefined) saved.push(step.save);
  }
  return { handle, saved, timer };
}
const change = (value: number): CapEvent => ({ type: "change", value });
const release = (current = 100): CapEvent => ({ type: "release", current });
const press: CapEvent = { type: "press" };
const answered = (turn: number): CapEvent => ({ type: "answered", turn });

test("F45: a drag is saved once, on release, and shows the draft until the write answers", () => {
  const dragging = run([press, change(70), change(40)]);
  expect(dragging).toMatchObject({ saved: [], timer: false });
  expect(shownCap(dragging.handle, 100, false)).toBe(40);
  expect(shownCap(dragging.handle, 100, true)).toBe(100);
  const released = run([release(), release()], dragging.handle);
  expect(released.saved).toEqual([40]);
  expect(shownCap(released.handle, 100, false)).toBe(40);
  expect(shownCap(run([answered(released.handle.turn)], released.handle).handle, 40, false)).toBe(40);
});

test("F45: a keyboard step is saved when the steps stop, or at once if the handle goes away first", () => {
  const stepped = run([change(99), change(98)]);
  expect(stepped).toMatchObject({ saved: [], timer: true });
  expect(run([{ type: "settle", current: 100 }], stepped.handle)).toMatchObject({ saved: [98], timer: false });
  // Unmount before the timer: the host releases the handle, and the timer finds nothing left.
  const gone = run([release()], stepped.handle);
  expect(gone.saved).toEqual([98]);
  expect(run([{ type: "settle", current: 100 }], gone.handle).saved).toEqual([]);
});

test("F45: Escape drops the drag, and the moves of the same drag choose nothing", () => {
  const { handle, saved, timer } = run([press, change(30), { type: "cancel", held: true }, change(20), release()]);
  expect([saved, timer, shownCap(handle, 100, false)]).toEqual([[], false, 100]);
  // The next drag is a choice again, and so is a key step after an Escape without a press.
  expect(run([press, change(20), release()], handle).saved).toEqual([20]);
  expect(run([change(99), { type: "cancel", held: false }, change(98), release()]).saved).toEqual([98]);
});

test("F45: a refused save puts the handle back where the data is", () => {
  const sent = run([press, change(40), release()]);
  const refused = run([answered(sent.handle.turn)], sent.handle).handle;
  expect(shownCap(refused, 100, false)).toBe(100);
  // The same value can be chosen again.
  expect(run([change(40), release()], refused).saved).toEqual([40]);
});

test("F45: an answer to an earlier save does not move a later choice", () => {
  const second = run([change(40), release(), change(60), release()]);
  expect(second.saved).toEqual([40, 60]);
  expect(shownCap(run([answered(1)], second.handle).handle, 40, false)).toBe(60);
  // Back to the value already on its way: nothing is written twice.
  expect(run([change(10), change(60), release()], second.handle).saved).toEqual([]);
  const dragging = run([answered(2), press, change(80)], second.handle).handle;
  expect(shownCap(dragging, 60, false)).toBe(80);
});

test("F45: a change from outside during a drag does not move the handle, the release decides", () => {
  const dragging = run([press, change(40)]).handle;
  expect(shownCap(dragging, 75, false)).toBe(40);
  expect(run([release(75)], dragging).saved).toEqual([40]);
  // The data already says what was chosen: nothing to write, and the data is shown again.
  const same = run([release(40)], dragging);
  expect(same.saved).toEqual([]);
  expect(shownCap(same.handle, 55, false)).toBe(55);
});
