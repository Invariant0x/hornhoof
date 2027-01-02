import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Loader, Stars } from "../../ui/web/bridge/Loading";
import { advance, emptyBar, type Bar } from "../../ui/web/bridge/shipLoading";

/** The bar after each step of one wait, in whole percents. */
function walk(steps: [number | undefined, number][]) {
  let bar: Bar = emptyBar;
  return steps.map(([percent, part]) => Math.round((bar = advance(bar, percent, part)).at * 100));
}

test("the download is the first and larger part of one bar that never goes back", () => {
  expect(walk([[undefined, 0], [0, 0], [50, 0], [40, 0], [100, 0], [undefined, 0], [undefined, 0.5], [undefined, 0.2], [undefined, 1]]))
    .toEqual([0, 0, 35, 35, 70, 70, 85, 85, 100]);
});

test("with the world on the server the bar is the page's own loading, and a later load starts anew", () => {
  expect(walk([[undefined, 0], [undefined, 0.5], [undefined, 0], [undefined, 1], [undefined, 1], [undefined, 0]]))
    .toEqual([0, 50, 50, 100, 100, 0]);
});

test("one loader with its bar while waiting, faded when the ship is there; the stars need no script", () => {
  const waiting = renderToStaticMarkup(<Loader percent={50} part={0} done={false} label="Loading" />);
  expect(waiting).toContain('role="progressbar"');
  expect(waiting).toContain('aria-valuenow="35"');
  expect(waiting).toContain("35%");
  expect(waiting).not.toContain("data-done");
  expect(renderToStaticMarkup(<Loader part={1} done label="Loading" />)).toContain("data-done");
  expect(renderToStaticMarkup(<Stars />).match(/<circle/g)).toHaveLength(320);
});
