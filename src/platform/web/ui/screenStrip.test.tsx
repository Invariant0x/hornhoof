import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { HeldNotice, ScreenStrip, Window } from "#controls";

const screen = (text?: string) =>
  renderToStaticMarkup(
    <ScreenStrip.Provider value={text ? <HeldNotice text={text} /> : null}>
      <Window title="Tasks" onClose={() => {}}>
        board
      </Window>
    </ScreenStrip.Provider>,
  );

it("gives the strip a row of its own above a screen's content, and none when there is nothing to say", () => {
  const held = screen("Held at 5%");
  expect(held.indexOf("Held at 5%")).toBeLessThan(held.indexOf("board"));
  expect(screen()).not.toContain('role="status"');
});
