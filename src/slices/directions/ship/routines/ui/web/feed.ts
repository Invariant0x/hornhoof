import type { WorldSnapshot } from "../../contract/world";

export type Load = (path: string) => Promise<WorldSnapshot | undefined>;
export type FeedState = { snapshot?: WorldSnapshot; error?: string };

/**
 * Keeps the latest snapshot. A failed poll keeps the last good snapshot, records
 * the error and is repeated by the next poll or by an explicit retry.
 */
export function createFeed(endpoint: string, load: Load, publish: (state: FeedState) => void) {
  let state: FeedState = {};
  let revision: number | undefined;
  let busy = false;
  let stopped = false;
  async function poll() {
    if (busy || stopped) return;
    busy = true;
    try {
      const next = await load(revision === undefined ? endpoint : `${endpoint}?since=${revision}`);
      if (next) {
        revision = next.revision;
        state = { snapshot: next };
      } else {
        state = { ...state, error: undefined };
      }
    } catch (error) {
      state = { ...state, error: error instanceof Error ? error.message : String(error) };
    } finally {
      busy = false;
    }
    if (!stopped) publish(state);
  }
  return {
    poll,
    /** Adopt a snapshot returned by an action. */
    adopt(next: WorldSnapshot) {
      revision = next.revision;
      state = { snapshot: next };
      if (!stopped) publish(state);
    },
    fail(message: string) {
      state = { ...state, error: message };
      if (!stopped) publish(state);
    },
    stop() {
      stopped = true;
    },
  };
}
