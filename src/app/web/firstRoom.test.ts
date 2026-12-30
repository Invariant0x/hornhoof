import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import order from "../../slices/directions/ship/shipyard/contract/first-order.json";
import type { Project } from "./project";
import { useWorkshop } from "./Workshop";

// The same file the server's test accepts: what the page writes and what the server takes cannot part.
test("the captain's first order on an empty ship of the world is the fitted one the server takes", () => {
  vi.stubGlobal("location", { hash: "" });
  const written: unknown[] = [];
  const server = {
    owner: true,
    credits: 500,
    shipyard: () => null,
    decor: () => undefined,
    work: () => undefined,
    putShipyard: async (ship: unknown) => written.push(ship) > 0,
  } as unknown as Project;
  let step = 0;
  function Captain() {
    const yard = useWorkshop(false, false, 0, "", server, undefined, { version: "1" });
    if (step === 0) {
      step = 1;
      yard.toggle(true);
    } else if (step === 1 && yard.bar) {
      step = 2;
      (yard.bar.props as { children: { props: { onBuild(id: number): void } } }).children.props.onBuild(order.job.id);
    } else if (step === 2 && yard.selection) {
      step = 3;
      yard.selection.confirm();
    }
    return null;
  }
  renderToStaticMarkup(createElement(Captain));
  vi.unstubAllGlobals();
  expect(written.map((ship) => JSON.parse(JSON.stringify(ship)))).toEqual([order]);
});
