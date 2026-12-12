// A stalled connection must release the form and allow the next read to run.
export async function fetchWithDeadline(path: string, init: RequestInit = {}, timeoutMs = 15000) {
  const deadline = AbortSignal.timeout(timeoutMs);
  const signal = init.signal ? AbortSignal.any([init.signal, deadline]) : deadline;
  const response = await fetch(path, { ...init, signal });
  // Keep the combined signal alive in WebKit and reject a response racing cancellation.
  signal.throwIfAborted();
  return response;
}
