import { act } from '@testing-library/react';
import { onTestFinished, vi } from 'vitest';

/* Whether the browser says this tab is seen, from now on as the returned function says it, with the event it fires. */
export function tabSeen(at: DocumentVisibilityState = 'visible') {
  let state = at;
  const spy = vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => state);
  onTestFinished(() => { spy.mockRestore(); });
  return (next: DocumentVisibilityState) => act(() => {
    state = next;
    document.dispatchEvent(new Event('visibilitychange'));
  });
}
