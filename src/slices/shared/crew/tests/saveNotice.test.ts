import { expect, test, vi } from "vitest";
import { saveNotice } from "../ui/web/saveNotice";
import { saveTeam } from "../ui/web/savedTeam";

const texts = { saved: "Saved", refused: "Not saved" };
const crew = { members: [], subscriptions: [], machines: [] };

function screen() {
  const shown: string[] = [];
  const notice = saveNotice((text) => shown.push(text));
  return { notice, last: () => shown.at(-1), shown };
}

function write() {
  let answer!: (ok: boolean) => void;
  let fail!: (reason: Error) => void;
  const promise = new Promise<boolean>((resolve, reject) => {
    answer = resolve;
    fail = reject;
  });
  return { promise, answer, fail };
}

test("the save of the crew answers with what the project answered", async () => {
  await expect(saveTeam({ put: vi.fn(async () => false) }, crew)).resolves.toBe(false);
  await expect(saveTeam({ put: vi.fn(async () => true) }, crew)).resolves.toBe(true);
});

test("without a project the crew is kept in the browser and the save succeeds", async () => {
  await expect(saveTeam(undefined, crew)).resolves.toBe(true);
});

test("success is said only after the write is confirmed", async () => {
  const { notice, last, shown } = screen();
  const save = write();
  const done = notice.report(save.promise, texts);
  expect(shown).not.toContain("Saved");
  save.answer(true);
  await done;
  expect(last()).toBe("Saved");
});

test("a refused or failed write is said as not saved, never as saved", async () => {
  for (const settle of [(w: ReturnType<typeof write>) => w.answer(false), (w: ReturnType<typeof write>) => w.fail(new Error("409"))]) {
    const { notice, last, shown } = screen();
    const save = write();
    const done = notice.report(save.promise, texts);
    settle(save);
    await done;
    expect(last()).toBe("Not saved");
    expect(shown).not.toContain("Saved");
  }
});

test("a host that gives no answer, as on pause, is told nothing", async () => {
  const { notice, last } = screen();
  await notice.report(undefined, texts);
  expect(last()).toBe("");
});

test("a late answer changes neither another screen nor a newer save", async () => {
  const left = screen();
  const first = write();
  const done = left.notice.report(first.promise, texts);
  left.notice.clear();
  first.answer(true);
  await done;
  expect(left.last()).toBe("");

  const again = screen();
  const older = write();
  const newer = write();
  const a = again.notice.report(older.promise, texts);
  const b = again.notice.report(newer.promise, texts);
  newer.answer(false);
  older.answer(true);
  await Promise.all([a, b]);
  expect(again.last()).toBe("Not saved");
});

test("F98: «not saved» is told as a refusal, a confirmed save is not", async () => {
  const said: [string, boolean][] = [];
  const notice = saveNotice((text, refused = false) => said.push([text, refused]));
  await notice.report(Promise.resolve(false), texts);
  expect(said.at(-1)).toEqual(["Not saved", true]);
  await notice.report(Promise.resolve(true), texts);
  expect(said.at(-1)).toEqual(["Saved", false]);
});

test("F98: a move learns that its write was kept after another screen was opened", async () => {
  const left = screen();
  const kept = write();
  const done = left.notice.follow(kept.promise, texts);
  left.notice.clear();
  kept.answer(true);
  expect([await done, left.last()]).toEqual([true, ""]);
  expect(await left.notice.follow(undefined, texts)).toBe(false);
});
