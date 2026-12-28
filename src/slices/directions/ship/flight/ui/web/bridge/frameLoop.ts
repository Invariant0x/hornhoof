// Suspend scheduling itself when the work panel or another tab owns the screen.
// No frame is consumed while hidden, including on a paused bridge.
export function frameLoop(
  draw: FrameRequestCallback,
  resume: () => void,
  request = requestAnimationFrame,
  cancel = cancelAnimationFrame,
) {
  let frame: number | undefined;
  function tick(time: number) {
    frame = request(tick);
    draw(time);
  }
  return (visible: boolean) => {
    if (visible === (frame !== undefined)) return;
    if (!visible) {
      cancel(frame!);
      frame = undefined;
    } else {
      resume();
      frame = request(tick);
    }
  };
}
