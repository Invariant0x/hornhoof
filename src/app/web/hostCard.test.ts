import { expect, test, vi } from "vitest";
import { knownOf, useAddressHost } from "./hostAddress";
import type { Panel } from "./panel";

// No DOM here: the hook is called as a function, its state is kept between calls and its effects are run by hand.
const hooks = vi.hoisted(() => ({ cells: [] as unknown[], at: 0, due: [] as (() => unknown)[] }));
vi.mock("react", async (original) => {
  const cell = (initial: unknown) => {
    const at = hooks.at++;
    if (!(at in hooks.cells)) hooks.cells[at] = initial;
    return at;
  };
  return {
    ...(await original<typeof import("react")>()),
    useState: (initial: unknown) => {
      const at = cell(typeof initial === "function" ? initial() : initial);
      return [hooks.cells[at], (next: unknown) => (hooks.cells[at] = next)];
    },
    useRef: (initial: unknown) => hooks.cells[cell({ current: initial })],
    useEffect: (effect: () => unknown, deps: unknown[]) => {
      const at = cell(undefined);
      const seen = hooks.cells[at] as unknown[] | undefined;
      hooks.cells[at] = deps;
      if (!seen || deps.some((d, i) => d !== seen[i])) hooks.due.push(effect);
    },
  };
});

/** The crew panel's props of the address with these windows open, after everything the change of them did. */
function crewOf(stack: readonly Panel[], terminalFrom = "setup") {
  const act = {
    setPanels: () => undefined,
    openProfile: () => undefined,
    openTerminal: () => undefined,
    setTerminalFrom: () => undefined,
    closeMeeting: () => undefined,
    selectWorkId: () => undefined,
    dispatch: () => undefined,
  };
  const shown = () => {
    hooks.at = 0;
    return useAddressHost(undefined, { stack, terminalFrom }, knownOf({ members: [] }, []), act, { open: () => undefined }).crew;
  };
  shown();
  for (const effect of hooks.due.splice(0)) effect();
  return shown();
}

test("the card of a subscription stays under its sign-in and its terminal and goes with the crew's screen", () => {
  crewOf(["crew"]).onOpenCard("claude");
  expect(crewOf(["crew", "provider"]).initialCardId).toBe("claude");
  expect(crewOf(["crew", "terminal"]).initialCardId).toBe("claude");
  expect(crewOf(["crew"]).initialCardId).toBe("claude");
  expect(crewOf(["tasks"]).initialCardId).toBeUndefined();
});
