import type { WorldLiveSnapshot } from '@hornhoof/protocol/world';
import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import { useStream } from '../live';
import type { Org } from '../types';

/* The world as the server keeps it, none until it answered, and the way to read it again. It is read when the map opens,
   when the company grows or its theme changes, and after a break of the stream, which may have said so meanwhile. */
export function useWorldState(org: Org): [WorldLiveSnapshot | null, () => void] {
  const [snapshot, setSnapshot] = useState<WorldLiveSnapshot | null>(null);
  const read = useCallback(() => {
    void api
      .get<WorldLiveSnapshot>('/api/world/state')
      .then(data => {
        if (data && data.company && Array.isArray(data.departments)) {
          setSnapshot(data);
        }
      })
      .catch(() => {
        /* Without an answer the map shows what the company itself says. */
      });
  }, []);

  useEffect(() => {
    read();
  }, [read, org.company.id, org.departments.length, org.agents.total, org.agents.working]);

  useStream(message => {
    if (message.type === 'org' || message.type === 'company_theme' || message.type === 'reconnected') read();
  });

  return [snapshot, read];
}
