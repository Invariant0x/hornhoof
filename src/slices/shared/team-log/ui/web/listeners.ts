/** Who is told of a change: the subscription `useSyncExternalStore` takes, shared by the chat's stores. */
export class Listeners {
  private readonly all = new Set<() => void>();

  readonly subscribe = (listener: () => void) => {
    this.all.add(listener);
    return () => {
      this.all.delete(listener);
    };
  };

  notify() {
    for (const listener of this.all) listener();
  }

  clear() {
    this.all.clear();
  }
}
