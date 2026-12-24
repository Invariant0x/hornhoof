// A conversation that stands at its end stays there as its content grows (a picture, a card, the dots); whoever
// scrolled up to read is not moved, and one's own line sent goes to the end.

import { useLayoutEffect, useRef, useState, type MouseEvent } from "react";

type Box = { scrollTop: number; readonly scrollHeight: number; readonly clientHeight: number };

/** How near the end still counts as standing at it. */
const NEAR = 60;

export function follower(box: () => Box | null) {
  let pinned = true;
  let top = 0;
  return {
    pin: () => void (pinned = true),
    leave: () => void (pinned = false),
    /** Only going up leaves the end: content that grew before the scroll was told of does not. */
    scrolled() {
      const el = box();
      if (!el) return;
      const end = el.scrollHeight - el.scrollTop - el.clientHeight < NEAR;
      pinned = end || (pinned && el.scrollTop >= top);
      top = el.scrollTop;
    },
    grown() {
      const el = box();
      if (el && pinned) el.scrollTop = el.scrollHeight;
    },
  };
}

/** For the scrolling box of a conversation. `own`: how many of its lines are one's own. A box that is hidden (a
    phone keeps the feed behind the list) shows its end when it gets its size. A button marked `data-unfold` opens
    what is being read: the reader stays where they are. */
export function useAtEnd(conversation: string, own: number) {
  const ref = useRef<HTMLDivElement>(null);
  const [{ pin, leave, scrolled, grown }] = useState(() => follower(() => ref.current));
  useLayoutEffect(pin, [conversation, own, pin]);
  // The box and each thing in it are watched for their size, anew only when those things are others.
  const watched = useRef<{ things: Element[]; sizes?: ResizeObserver }>({ things: [] });
  useLayoutEffect(() => {
    grown();
    if (!ref.current || typeof ResizeObserver !== "function") return;
    const things = [ref.current, ...ref.current.children];
    const before = watched.current;
    if (things.length === before.things.length && things.every((el, i) => el === before.things[i])) return;
    before.sizes?.disconnect();
    const sizes = new ResizeObserver(grown);
    for (const el of things) sizes.observe(el);
    watched.current = { things, sizes };
  });
  useLayoutEffect(
    () => () => {
      watched.current.sizes?.disconnect();
      watched.current = { things: [] };
    },
    [],
  );
  const onClickCapture = (e: MouseEvent<HTMLElement>) => {
    if ((e.target as Element).closest("[data-unfold]")) leave();
  };
  return { ref, onScroll: scrolled, onClickCapture };
}
