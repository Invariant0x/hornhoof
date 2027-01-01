// What the bridge shows while the world is not there: space, stars and one loader.
import { useRef } from "react";
import { BrandMark } from "#controls";
import { advance, emptyBar } from "./shipLoading";
import styles from "./Bridge.module.css";

// The same sky on every visit, scattered once: a fixed sequence instead of chance.
const WIDTH = 1600,
  HEIGHT = 1000;
const spread = (n: number, step: number) => (n * step) % 1;
const STARS = Array.from({ length: 320 }, (_, i) => ({
  x: Math.round(spread(i + 1, 0.7548776662) * WIDTH),
  y: Math.round(spread(i + 1, 0.5698402909) * HEIGHT),
  r: 0.7 + spread(i + 1, 0.3819660113) ** 4 * 1.5,
  opacity: 0.3 + spread(i + 1, 0.2360679775) * 0.6,
}));

function field(bright: boolean) {
  return STARS.filter((_, i) => (i % 9 === 0) === bright).map(({ x, y, r, opacity }) => (
    <circle key={x + ":" + y} cx={x} cy={y} r={bright ? r + 0.6 : r} opacity={bright ? 0.9 : opacity} />
  ));
}
const sky = (
  <>
    <g>{field(false)}</g>
    <g className={styles.bright}>{field(true)}</g>
  </>
);

export function Stars() {
  return (
    <svg aria-hidden="true" className={styles.stars} viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="xMidYMid slice">
      {sky}
    </svg>
  );
}

/** One bar for the whole wait: the server's download, if any, and then the page's own loading. It fades when done. */
export function Loader({ percent, part, done, label }: { percent?: number; part: number; done: boolean; label: string }) {
  const bar = useRef(emptyBar);
  bar.current = advance(bar.current, percent, part);
  const shown = Math.floor(bar.current.at * 100);
  return (
    <div className={styles.loading} data-loader data-done={done || undefined}>
      <BrandMark />
      <div className={styles.bar} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={shown}>
        <span style={{ transform: `scaleX(${bar.current.at})` }} />
      </div>
      <span className={styles.percent}>{shown}%</span>
    </div>
  );
}
