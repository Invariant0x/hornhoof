// A stalled connection must release the form and allow the next read to run.
export function fetchWithDeadline(path: string, init: RequestInit = {}, timeoutMs = 15000) {
  const deadline = AbortSignal.timeout(timeoutMs);
  const signal = init.signal ? AbortSignal.any([init.signal, deadline]) : deadline;
  return fetch(path, { ...init, signal });
}
