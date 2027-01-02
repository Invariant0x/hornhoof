import { expect, test } from "vitest";
import { follower, opener } from "../ui/web/atEnd";

/** A box 600 high over `height` of content; like the browser's, it scrolls no further than its end. */
function box(height: number) {
  let top = 0;
  return {
    clientHeight: 600,
    scrollHeight: height,
    get scrollTop() {
      return top;
    },
    set scrollTop(to: number) {
      top = Math.max(0, Math.min(to, this.scrollHeight - this.clientHeight));
    },
  };
}

function opened() {
  const el = box(900);
  const at = follower(() => el);
  at.grown();
  return { el, at };
}

test("a picture that loads late leaves the reader at the end at the end", () => {
  const { el, at } = opened();
  expect(el.scrollTop).toBe(300);
  // The picture gets its height before the browser tells of the scroll to the end.
  el.scrollHeight = 1156;
  at.scrolled();
  at.grown();
  expect(el.scrollTop).toBe(556);
});

test("who scrolled up to read is not moved, and one's own line goes to the end", () => {
  const { el, at } = opened();
  at.scrolled();
  el.scrollTop = 100;
  at.scrolled();
  el.scrollHeight = 1156;
  at.grown();
  expect(el.scrollTop).toBe(100);
  at.pin();
  at.leave();
  at.grown();
  expect(el.scrollTop).toBe(100);
  at.pin();
  at.grown();
  expect(el.scrollTop).toBe(556);
});

/** A box scrolled to 300 whose own top is 50 down the screen, with answers so far down its content. */
const feed = (...at: number[]) =>
  ({
    clientHeight: 600,
    scrollTop: 300,
    getBoundingClientRect: () => ({ top: 50 }),
    querySelectorAll: () => at.map((y) => ({ getBoundingClientRect: () => ({ top: 50 + y - 300 }) })),
  }) as unknown as HTMLElement;

test("opened with unread answers, the box goes to the first of them, once", () => {
  const first = (unread: number) => opener()(feed(100, 400, 700), "a", unread);
  expect([first(2), first(9), first(0)]).toEqual([400, 100, undefined]);
  const open = opener();
  open(feed(100, 400, 700), "a", 2);
  expect(open(feed(100, 400, 700), "a", 2)).toBeUndefined();
});

test("a conversation shown from memory, then emptied and loaded again, stands at the first unread of what was loaded", () => {
  const open = opener();
  open(feed(100), "a", 2);
  expect(open(feed(), "a", null)).toBeUndefined();
  expect(open(feed(100, 400, 700), "a", 2)).toBe(400);
});

test("while an in-place refresh is waiting, opening waits for the new lines and then places once", () => {
  const open = opener();
  expect(open(feed(100), "a", 2, true)).toBeUndefined();
  expect(open(feed(100, 400, 700), "a", 2, false)).toBe(400);
  expect(open(feed(100, 400, 700), "a", 2, true)).toBeUndefined();
  expect(open(feed(100, 400, 700), "a", 2, false)).toBeUndefined();
});
