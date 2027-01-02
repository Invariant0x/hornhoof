/** What a person does to move through the history; typing and a mouse merely passing over are none of it. */
const byHand = (event: Event) =>
  event.type === "wheel" ||
  event.type === "touchstart" ||
  event.type === "mousedown" ||
  (event.type === "keydown" && (event as KeyboardEvent).key?.startsWith("Page") === true);

/**
 * After the channel's own reconnect the screen is cleared and filled again, and a `scroll` event of the old,
 * longer screen can reach xterm after the new lines: it takes that for a person reading the history and leaves
 * the view at its top. From a redraw until the person touches the console, such an event is followed by a
 * return to the input line. Once they have, nothing moves them.
 */
export function keepBottom(root: Pick<EventTarget, "addEventListener" | "removeEventListener">, toBottom: () => void) {
  let following = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  // Capture on the container runs before xterm's own handler on its viewport, hence the later task.
  const scrolled = () => {
    if (!following) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (following) toBottom();
    });
  };
  root.addEventListener("scroll", scrolled, true);
  return {
    redrawn() {
      following = true;
    },
    person(event?: Event) {
      if (event && byHand(event)) following = false;
    },
    dispose() {
      following = false;
      clearTimeout(timer);
      root.removeEventListener("scroll", scrolled, true);
    },
  };
}
