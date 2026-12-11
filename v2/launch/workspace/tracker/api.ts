import { useCallback, useEffect, useRef, useState } from 'react';
export type Step = { title: string; criterion: string };
export type Goal = Step & {
  id: string;
  parent?: string;
  state: 'ready' | 'assigned' | 'review' | 'done' | 'plan' | 'revision';
  reviews?: { result: string; feedback: string }[];
  assignee?: string;
  result?: string;
  pending?: boolean;
  done: number;
  total: number;
  canReport: boolean;
};
export type Board = {
  version: number;
  goals: Goal[];
  canManage: boolean;
  agents?: { id: string; name: string }[];
  providers?: string[];
};
export type Proposal = { question?: string; criterion?: string; steps?: Step[] };
const endpoint = '/api/team/tracker';
export class Failure extends Error {
  constructor(public status: number) {
    super(String(status));
  }
}
export async function query<T>(body?: object, signal?: AbortSignal, path = endpoint): Promise<T> {
  const response = await fetch(
    path,
    body
      ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body), signal }
      : { signal },
  );
  if (!response.ok) throw new Failure(response.status);
  return response.json();
}
export function propose(body: object, signal: AbortSignal) {
  return query<{ version: number; proposal: Proposal }>(body, signal, endpoint + '/plan');
}
export function useBoard() {
  const [board, set] = useState<Board | null>(null),
    [unavailable, failed] = useState(false);
  const lifetime = useRef<AbortController | null>(null);
  const receive = useCallback((next: Board) => set((old) => (old && old.version > next.version ? old : next)), []);
  const refresh = useCallback(async () => {
    const controller = lifetime.current;
    if (!controller || document.hidden) return;
    try {
      const next = await query<Board>(undefined, controller.signal);
      if (!controller.signal.aborted) {
        receive(next);
        failed(false);
      }
    } catch {
      if (!controller.signal.aborted) failed(true);
    }
  }, [receive]);
  useEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      await refresh();
      if (!controller.signal.aborted) timer = setTimeout(poll, 8000);
    }
    void poll();
    document.addEventListener('visibilitychange', refresh);
    return () => {
      clearTimeout(timer);
      controller.abort();
      lifetime.current = null;
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [refresh]);
  return { board, receive, refresh, unavailable };
}
