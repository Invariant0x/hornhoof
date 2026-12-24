import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { Clock } from "../ui/web/bridge/Console";
import { expect, test } from "vitest";
import { phaseAt } from "../ui/web/scene";
test("the closed hull opens once and stays open", () => {
  expect([-0.1, 0, 0.9, 1.8, 8].map(phaseAt)).toEqual([0, 0, 0.5, 1, 1]);
});

test("before the flight the owner is not told that only the owner can pause", () => {
  const clock = (flightStarted: boolean) =>
    renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <Clock state={{ flightStarted } as never} paused={false} canPause={false} toggle={() => undefined} />
      </LocaleProvider>,
    );
  expect(clock(false)).not.toContain("Only the owner can pause");
  expect(clock(true)).toContain("Only the owner can pause");
});
