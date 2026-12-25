/**
 * What this window is still letting go of, by console: its own unfinished detach, or an attach closed before
 * its answer. The next attach of the same console waits for it, but never long: a hung request must not keep
 * the screen on «opening», and the server then says who holds the console.
 */
export function createReleases(limitMs = 1500) {
  const pending = new Map<string, Promise<unknown>>();
  return {
    add(key: string, done: Promise<unknown>) {
      const earlier = pending.get(key);
      const all: Promise<unknown> = Promise.allSettled([earlier, done]).then(() => {
        if (pending.get(key) === all) pending.delete(key);
      });
      pending.set(key, all);
    },
    /** Nothing when there is nothing to wait for: an attach with no release pending goes at once. */
    wait(key: string): Promise<void> | undefined {
      const all = pending.get(key);
      if (!all) return;
      return new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, limitMs);
        void all.then(() => {
          clearTimeout(timer);
          resolve();
        });
      });
    },
  };
}
