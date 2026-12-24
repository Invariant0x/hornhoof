import { lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { LocaleProvider } from "#locale";
import { Access } from "./Access";
import { cleanReloadParam, markShellBooted, ShellBoundary } from "./ShellBoundary";
import ui from "./access.module.css";
import { allowStorageWrites } from "#api";
import { storageWrites } from "./project";
import "../../platform/web/fonts.css";
import { learnSaid } from "./said";

learnSaid();
allowStorageWrites(storageWrites);
markShellBooted();
const cleanedUrl = cleanReloadParam(location.href);
if (cleanedUrl || history.state?.hhRecovering) {
  try {
    const state = history.state?.hhRecovering ? { ...history.state, hhRecovering: undefined } : history.state;
    history.replaceState(state, "", cleanedUrl ?? location.href);
  } catch {
    /* Standalone file preview may disallow history updates. */
  }
}

// The sign-in screen has no dependency on Three.js, the terminal or a ship.
const Bridge = lazy(() => import("./preview"));
createRoot(document.getElementById("root")!).render(
  <LocaleProvider>
    <ShellBoundary>
      <Access>
        {(server, logout) => (
          <ShellBoundary>
            <Suspense
              fallback={
                <div className={ui.wait} role="status">
                  Hornhoof
                </div>
              }
            >
              <Bridge server={server} logout={logout} />
            </Suspense>
          </ShellBoundary>
        )}
      </Access>
    </ShellBoundary>
  </LocaleProvider>,
);
