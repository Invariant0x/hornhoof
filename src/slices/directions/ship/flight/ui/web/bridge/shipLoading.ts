// A missing link has a short deadline. Once the view starts fetching layers,
// allow the same interval as the server does for one asset request.
export function shipLoading(fail: () => void) {
  let timer: number | undefined;
  let last = -1;
  function clear() {
    clearTimeout(timer);
    timer = undefined;
    last = -1;
  }
  return {
    clear,
    wait() {
      if (timer === undefined) timer = window.setTimeout(fail, 25_000);
    },
    progress(part: number) {
      if (timer === undefined || !(part > last)) return;
      last = part;
      clearTimeout(timer);
      timer = window.setTimeout(fail, 60_000);
    },
  };
}
