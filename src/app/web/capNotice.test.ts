import { expect, it } from "vitest";
import bridge from "../../slices/directions/ship/flight/ui/web/bridge/Bridge.tsx?raw";
import host from "./preview.tsx?raw";

// The word of a reached threshold was a passing status: four seconds, and gone with the panel it was set in.
it("a reached threshold stands on the screen while the work does", () => {
  // Over the bridge while nothing covers it; every full screen has it in a row of its own.
  expect(bridge).toContain("{strip && !activePage && !mapVisible && <div className={styles.strip}>{strip}</div>}");
  expect(host).toContain("<ScreenStrip.Provider value={stopped && !showGuide ? <HeldNotice text={stopped} /> : null}>");
  expect(host).not.toContain("announce(stopped)");
  // All work stopped takes the same place, and the threshold is not said beside it.
  expect(host).toContain("const stopped = paused ? t.halted : capNews(rosterDirectory, language);");
});
