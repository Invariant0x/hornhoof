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

/** Asked after each render: where to scroll so that a conversation just shown stands at the first of its `unread`
    answers, the last ones of the feed. `null`: its lines are not here, so what stood before does not count;
    `waiting`: an in-place refresh is still under way. */
export function opener() {
  let done = "";
  return (box: HTMLElement | null, conversation: string, unread: number | null, waiting = false): number | undefined => {
    // A feed behind the list (a phone) is not open yet.
    if (!box?.clientHeight || unread === null) return void (done = "");
    if (done === conversation || waiting) return;
    done = conversation;
    const answers = box.querySelectorAll("[data-answer]");
    const first = unread > 0 ? answers[Math.max(0, answers.length - unread)] : undefined;
    return first && box.scrollTop + first.getBoundingClientRect().top - box.getBoundingClientRect().top;
  };
}

/** For the scrolling box of a conversation. `own`: how many of its lines are one's own. A box that is hidden (a
    phone keeps the feed behind the list) shows its end when it gets its size. A button marked `data-unfold` opens
    what is being read: the reader stays where they are. `unread`: the answers not seen yet, `null` while there
    are no lines; a conversation opened with some stands at the first of them. `waiting`: a refresh is under way. */
export function useAtEnd(conversation: string, own: number, unread: number | null = 0, waiting = false) {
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
  // After the end is taken: opening goes back to where reading stopped.
  const [firstUnread] = useState(opener);
  useLayoutEffect(() => {
    const el = ref.current;
    const top = firstUnread(el, conversation, unread, waiting);
    if (!el || top === undefined) return;
    el.scrollTop = top;
    if (el.scrollHeight - el.scrollTop - el.clientHeight >= NEAR) leave();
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
