import type { ModelOption } from "@contract";
import { throughBusy } from "./busy";
import { normalizeModels } from "./profile";

export type Catalog = { key: string; status: "loading" | "ready" | "error"; models: readonly ModelOption[] };

/**
 * The model list of a card's subscription (the effect of the card): loading, then the list, or a failure the card shows
 * with its retry. A busy server is waited out first (F46), so the failure is shown only after the last try.
 */
export function readCatalog(key: string, load: (signal: AbortSignal) => Promise<readonly ModelOption[]>, set: (catalog: Catalog) => void) {
  const controller = new AbortController();
  set({ key, status: "loading", models: [] });
  void throughBusy(load, controller.signal).then(
    (raw) => {
      if (controller.signal.aborted) return;
      const models = normalizeModels(raw);
      set({ key, status: models.length ? "ready" : "error", models });
    },
    () => !controller.signal.aborted && set({ key, status: "error", models: [] }),
  );
  return () => controller.abort();
}
