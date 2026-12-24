import { expect, test } from "vitest";
import { follower } from "../ui/web/atEnd";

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
