import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { heardAgain } from '../src/live';
import { useWorldState } from '../src/screens/world-state';
import { useInboxCount } from '../src/ui/Inbox';
import { mockApi, ORG } from './api-mock';
import { fakeStream } from './fake-stream';

/* A stream that broke, as of a tab that was hidden, may have missed news: what is shown from it is read again (#2262). */
describe('what is read again after a break of the stream', () => {
  it('the count of unread letters on an employee window', async () => {
    fakeStream();
    mockApi({ 'GET /api/agents/b1/inbox?limit=1': [200, { unreadCount: 4, letters: [] }] });
    const { result } = renderHook(() => useInboxCount('b1', 'b1', 2));
    expect(result.current[0]).toBe(2);
    act(() => heardAgain());
    await waitFor(() => expect(result.current[0]).toBe(4));
  });

  it('the world the map shows', async () => {
    fakeStream();
    const calls = mockApi({ 'GET /api/world/state': [200, { company: {}, departments: [] }] });
    const read = () => calls.filter(call => call.path === '/api/world/state').length;
    renderHook(() => useWorldState(ORG));
    await waitFor(() => expect(read()).toBe(1));
    act(() => heardAgain());
    await waitFor(() => expect(read()).toBe(2));
  });
});
