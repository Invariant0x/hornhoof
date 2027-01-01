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

/** The server's download of the world is the first and larger part of the bar. */
const DOWNLOAD = 0.7;

export type Bar = { at: number; from: number };
export const emptyBar: Bar = { at: 0, from: 0 };

/** The bar after `percent` of the download and `part` of the page's own loading. It never goes back; only a load
 * that follows a full bar starts anew. */
export function advance(bar: Bar, percent: number | undefined, part: number): Bar {
  const was = bar.at === 1 && part < 1 ? emptyBar : bar;
  const from = percent === undefined ? was.from : DOWNLOAD;
  const now = percent === undefined ? from + (1 - from) * part : (DOWNLOAD * percent) / 100;
  return { from, at: Math.min(1, Math.max(was.at, now)) };
}
