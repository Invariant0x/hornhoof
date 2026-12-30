import type { mountOrbit } from "./orbit";

// The host makes this a build-time decision. A self-contained review or art
// build has no host configuration. In a package-only build even the model
// URLs stay outside Vite's asset graph.
declare const __HORNHOOF_MOUNTED__: boolean;
export const mountedOnly = typeof __HORNHOOF_MOUNTED__ !== "undefined" && __HORNHOOF_MOUNTED__;
const standalone = mountedOnly ? undefined : () => import("./standaloneScene");

export async function standaloneAssets() {
  if (!standalone) throw Error("The model catalogue needs a standalone build");
  return (await standalone()).assets;
}

export function mountStandalone(...args: Parameters<typeof mountOrbit>) {
  if (!standalone) throw Error("A ship package is required");
  let disposed = false;
  let release: (() => void) | undefined;
  standalone().then(({ mountOrbit }) => {
    if (!disposed) release = mountOrbit(...args);
  }).catch(() => {
    if (!disposed) args[2].onStatus("error");
  });
  return () => {
    disposed = true;
    release?.();
  };
}
