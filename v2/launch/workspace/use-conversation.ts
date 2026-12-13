import { fetchWithDeadline } from './request';
import { assignAgent, type EndpointChoice } from './subscriptions/assign';
import { useEffect, useRef, useState } from 'react';

type Message = { id: string; provider: string; text: string };
type Turn = Message & { state: string; reply?: string; steps?: string[]; replyAt?: number; at?: number };
type View = {
  companyGoal?: { id: string; title: string };
  inbox?: { total: number; unread: number };
  turns: Turn[];
  models: { id: string; name: string }[];
  selectedProvider?: string;
  endpointChoices?: Record<string,EndpointChoice>;
};
type Reader = { refresh(): void; accept(view: View): void };

export const awaitingReply = (turn: Turn) => turn.state === 'queued' || turn.state === 'running';

export function conversationModel(view: View | null) {
  if (!view) return undefined;
  if (view.selectedProvider) return view.models.find(m => m.id === view.selectedProvider);
  return view.models[0];
}

async function conversation(path: string, init: RequestInit): Promise<View> {
  const response = await fetchWithDeadline(path, init);
  if (!response.ok) throw Error('Could not read the conversation');
  return response.json();
}

export function useConversation(visible: boolean, path: string) {
  const [view, setView] = useState<View | null>(null);
  const [unavailable, setUnavailable] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const reader = useRef<Reader | null>(null);
  useEffect(() => {
    if (!visible) { setConfirmed(false); return; }
    let timer: ReturnType<typeof setTimeout>;
    let pending: AbortController | undefined;
    function stop() {
      clearTimeout(timer);
      pending?.abort();
    }
    function accept(next: View) {
      stop();
      setView(next);
      setUnavailable(false);
      setConfirmed(true);
      if (!document.hidden) timer = setTimeout(refresh, next.turns.some(awaitingReply) ? 650 : 4500);
    }
    async function read() {
      stop();
      if (document.hidden) return;
      const request = new AbortController();
      pending = request;
      try {
        const next = await conversation(path, { signal: request.signal });
        if (!request.signal.aborted) accept(next);
      } catch {
        if (request.signal.aborted) return;
        setUnavailable(true);
        setConfirmed(false);
        timer = setTimeout(refresh, 4500);
      }
    }
    const refresh = () => void read();
    reader.current = { refresh, accept };
    refresh();
    document.addEventListener('visibilitychange', refresh);
    return () => {
      reader.current = null;
      setConfirmed(false);
      stop();
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [visible, path]);

  async function submit(message: Message) {
    const currentReader = reader.current;
    const next = await conversation(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(message),
    });
    if (reader.current === currentReader) currentReader?.accept(next);
  }

  async function chooseProvider(base: string, provider: string): Promise<void> {
    const currentReader = reader.current;
    if (!confirmed || !view || !currentReader) throw Error('Could not set provider');
    try {
      await assignAgent(base, provider, view.selectedProvider ?? '', undefined, view.endpointChoices?.[provider]?.version);
      if (currentReader && reader.current === currentReader) {
        setView(previous => previous ? { ...previous, selectedProvider: provider } : previous);
      }
    } finally {
      if (currentReader && reader.current === currentReader) {
        currentReader.refresh();
      }
    }
  }

  return { view, unavailable, confirmed, submit, chooseProvider, refresh: () => reader.current?.refresh() };
}
