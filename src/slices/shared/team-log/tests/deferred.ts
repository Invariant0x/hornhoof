/** A promise a test settles by hand. The executor of `new Promise` runs at once, inside the
    constructor, so the resolvers returned are always the promise's own: the placeholders are never seen. */
export function deferred<T>() {
  let resolve: (value: T) => void = () => undefined;
  let reject: (reason: unknown) => void = () => undefined;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}
