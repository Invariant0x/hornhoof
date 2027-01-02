import { afterEach, expect, test, vi } from "vitest";
import { autosave, type SaveSettings } from "../ui/web/autosave";

const initial = { name: "Keel", motion: true };
const named = (name: string) => ({ name, motion: true });

function setup(onSave = vi.fn<SaveSettings>(() => true)) {
  vi.useFakeTimers();
  const report = vi.fn();
  const saver = autosave(initial, () => ({ participant: false, onSave }), report);
  return { saver, onSave, report };
}

afterEach(() => { vi.useRealTimers(); });

test("a pause saves the latest name once, blur, Enter or closing flush the current draft immediately", async () => {
  const { saver, onSave } = setup();
  saver.change(named("Ma"));
  await vi.advanceTimersByTimeAsync(300);
  saver.change(named(" Mars "));
  await vi.advanceTimersByTimeAsync(300);
  expect(onSave).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(100);
  expect(onSave).toHaveBeenCalledWith(named("Mars"));
  saver.change(named("Venus"));
  await saver.flush();
  await saver.flush();
  await vi.runAllTimersAsync();
  expect(onSave).toHaveBeenCalledTimes(2);
  expect(onSave).toHaveBeenLastCalledWith(named("Venus"));
});

test("while a write is pending, closing keeps only the latest edit, even a change back to the initial name", async () => {
  let finish!: (saved: boolean) => void;
  const first = new Promise<boolean>((resolve) => { finish = resolve; });
  const { saver, onSave } = setup(vi.fn<SaveSettings>(() => true).mockReturnValueOnce(first));
  saver.change(named("Mars"));
  void saver.flush();
  saver.change(named("Venus"));
  await vi.advanceTimersByTimeAsync(500);
  saver.change(initial);
  void saver.flush();
  expect(onSave).toHaveBeenCalledTimes(1);
  finish(true);
  await vi.runAllTimersAsync();
  expect(onSave.mock.calls).toEqual([[named("Mars")], [initial]]);
});

test("the switch saves immediately with the confirmed name, even while an incomplete name stays editable", async () => {
  const { saver, onSave, report } = setup();
  saver.change(named("Nova"));
  await saver.flush();
  saver.change({ name: "X", motion: false }, true);
  expect(onSave).toHaveBeenLastCalledWith({ name: "Nova", motion: false });
  await vi.runAllTimersAsync();
  expect(report).toHaveBeenLastCalledWith("invalid");
});

test("a refusal leaves the edit available for Enter and an older result never replaces newer typing", async () => {
  const { saver, onSave, report } = setup(vi.fn<SaveSettings>(() => true).mockReturnValueOnce(false));
  saver.change(named("Nova"));
  await saver.flush();
  expect(report).toHaveBeenLastCalledWith("failed");
  expect(saver.receive(named("Older"))).toBe(false);
  await saver.flush();
  expect(onSave.mock.calls).toEqual([[named("Nova")], [named("Nova")]]);
  expect(report).toHaveBeenLastCalledWith(undefined);
});

test("a name the server did not take holds back only itself: the switch is kept", async () => {
  const { saver, onSave, report } = setup(vi.fn<SaveSettings>((value) => value.name === "Keel"));
  saver.change(named("Nova"));
  await saver.flush();
  saver.change({ name: "Nova", motion: false }, true);
  await vi.runAllTimersAsync();
  expect(onSave).toHaveBeenLastCalledWith({ name: "Keel", motion: false });
  expect(report).toHaveBeenLastCalledWith("failed");
  await saver.flush();
  expect(onSave).toHaveBeenLastCalledWith({ name: "Nova", motion: false });
});
