import { Fragment, lazy, Suspense, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { AgentWindowLayout, WordButton } from '../../../apps/web/src/screens/AgentWindowLayout';
import { Navigation, type Camera } from './navigation';
import { PanelFrame } from '../../../apps/web/src/ui/SidePanels';
import { AddPicture } from '../../../apps/web/src/ui/AddPicture';
import { ChatEntry } from '../../../apps/web/src/ui/AgentChat';
import { useChatScroll } from '../../../apps/web/src/ui/chat-scroll';
import {
  CARD_ICON,
  CHAT_ICON,
  INBOX_ICON,
  NOTEBOOK_ICON,
  SEND_ICON,
  TERMINAL_ICON,
} from '../../../apps/web/src/ui/agent-window-icons';
import { SectionGlyph } from '../../../apps/web/src/ui/shell-glyphs';
import { LanguageContext, loadMessages, useT } from '../../../apps/web/src/i18n';
import type { Language } from '../../../apps/web/src/i18n/plural';
import type { Messages } from '../../../apps/web/src/i18n/en';

const Terminal = lazy(() =>
  import('../../../apps/web/src/ui/AgentTerminal').then((m) => ({ default: m.AgentTerminal })),
);
const el = (id: string) => document.getElementById(id)!;
type Turn = { id: string; text: string; reply?: string; state: string; at?: number };
type Model = { id: string; name: string };
type View = { welcome: { id: string }; turns: Turn[]; models: Model[] };
type Options = {
  company: { name: string };
  pack: { id: string; surface?: string; opening?: Record<string, string> };
  language: Language;
  labels: Record<string, string>;
};
type Mode = 'open' | 'minimized' | 'closed';

function Conversation({
  options,
  mode,
  setMode,
  initial,
}: {
  options: Options;
  mode: Mode;
  setMode: (m: Mode) => void;
  initial: View | null;
}) {
  const { labels } = options,
    t = useT(),
    box = useRef<HTMLElement>(null);
  const [terminal, setTerminal] = useState(false),
    [view, setView] = useState<View | null>(initial),
    [selected, select] = useState(''),
    [text, edit] = useState(''),
    [sending, setSending] = useState(false),
    [failed, fail] = useState(false),
    [revision, bump] = useState(0);
  const firstRead = useRef(Boolean(initial));
  const retry = useRef<{ id: string; text: string; provider: string } | null>(null);
  const model = view?.models.find((m) => m.id === selected) || view?.models[0];
  useEffect(() => {
    if (mode === 'closed') return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      clearTimeout(timer);
      if (controller.signal.aborted || document.hidden) return;
      let delay = 4500;
      try {
        const res = await fetch('/api/orchestrator', { signal: controller.signal });
        if (!res.ok) throw Error();
        const data: View = await res.json();
        if (controller.signal.aborted) return;
        setView(data);
        fail(false);
        if (data.turns.some((m) => ['running', 'queued'].includes(m.state))) delay = 650;
      } catch {
        if (controller.signal.aborted) return;
        fail(true);
      }
      timer = setTimeout(refresh, delay);
    }
    if (firstRead.current) {
      firstRead.current = false;
      timer = setTimeout(
        refresh,
        initial?.turns.some((turn) => ['queued', 'running'].includes(turn.state)) ? 650 : 4500,
      );
    } else refresh();
    document.addEventListener('visibilitychange', refresh);
    return () => {
      controller.abort();
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [mode, revision]);
  const turns = view?.turns || [];
  const { log, onScroll } = useChatScroll(
    !terminal && mode === 'open',
    turns.map((v) => v.id + v.state + v.reply?.length).join('/'),
  );
  async function send() {
    const message = text.trim();
    if (sending || !message || !model) return;
    if (retry.current?.text !== message || retry.current?.provider !== model.id)
      retry.current = {
        id: 'msg_' + Date.now().toString(16) + crypto.randomUUID().replaceAll('-', ''),
        text: message,
        provider: model.id,
      };
    setSending(true);
    try {
      const res = await fetch('/api/orchestrator', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(retry.current),
      });
      if (!res.ok) throw Error();
      retry.current = null;
      edit('');
      bump((v) => v + 1);
    } catch {
      fail(true);
    } finally {
      setSending(false);
    }
  }
  if (mode === 'closed') return null;
  const welcome = options.pack.opening?.[options.language] || options.pack.opening?.en || labels.welcome;
  const action = terminal ? t.window.showChat : t.window.showTerminal;
  const connect = (
    <a href="#plans" className="btn small ghost">
      {t.shell.tabs.subscriptions}
    </a>
  );
  const connectAction = (
    <div className="chat-connect">
      <a href="#plans" className="btn">
        <SectionGlyph section="subscriptions" egypt={options.pack.surface === 'papyrus'} />
        {labels.plans}
      </a>
    </div>
  );
  const settings = (close: () => void) => (
    <PanelFrame label={t.window.card} onClose={close}>
      <div className="model-card">
        <label>
          {labels.replyModel}
          <select
            id="agent-model"
            value={model?.id || ''}
            disabled={!model}
            onChange={(e) => {
              select(e.target.value);
              close();
            }}
          >
            {view?.models.map((m) => (
              <option key={m.id} value={m.id}>
                {labels[m.id] || m.name}
              </option>
            ))}
          </select>
        </label>
        {connect}
      </div>
    </PanelFrame>
  );
  const title = labels.orchestrator;
  return (
    <AgentWindowLayout
      id="agent-window"
      title={title}
      terminal={terminal}
      box={box}
      currentTask={undefined}
      requests={[]}
      onRequestsChanged={() => {}}
      onClose={() => setMode('closed')}
      place={{
        minimized: mode === 'minimized',
        dock: el('agent-dock'),
        onMinimize: () => setMode('minimized'),
        onRestore: () => setMode('open'),
      }}
      toolbar={
        <span id={terminal ? 'chat-tab' : 'terminal-tab'}>
          <WordButton
            label={action}
            icon={terminal ? CHAT_ICON : TERMINAL_ICON}
            both
            onClick={() => {
              setTerminal(!terminal);
              bump((v) => v + 1);
            }}
          />
        </span>
      }
      panels={[
        { id: 'inbox', label: t.agentInbox.panel, icon: INBOX_ICON, disabled: true, render: () => null },
        { id: 'notebook', label: t.window.notebook, icon: NOTEBOOK_ICON, disabled: true, render: () => null },
        { id: 'card', label: t.window.card, icon: CARD_ICON, render: settings },
      ]}
    >
      {terminal ? (
        model ? (
          <Suspense fallback={<div className="t-load">{labels.openingAgent}</div>}>
            <Terminal
              key={model.id}
              path={'/api/orchestrator/terminal?provider=' + encodeURIComponent(model.id)}
              program="OpenCode"
              onGone={() => fail(true)}
            />
          </Suspense>
        ) : (
          <div id="terminal-pane" className="t-log t-wait">
            <p>{labels.noAgentModel}</p>
            {connectAction}
          </div>
        )
      ) : (
        <>
          <div
            id="conversation-log"
            className="t-log chat"
            role="log"
            aria-label={t.window.chat.conversation}
            ref={log}
            onScroll={onScroll}
          >
            <ChatEntry side="agent" who={title}>
              {welcome}
            </ChatEntry>
            {turns.map((turn) => (
              <Fragment key={turn.id}>
                <ChatEntry side="person" who={labels.you} at={turn.at ? new Date(turn.at).toISOString() : undefined}>
                  {turn.text}
                </ChatEntry>
                <ChatEntry side="agent" who={title}>
                  {turn.reply || (['queued', 'running'].includes(turn.state) ? labels.waitingReply : labels.agentError)}
                </ChatEntry>
              </Fragment>
            ))}
            {!model && view && connectAction}
          </div>
          <form
            id="agent-compose"
            className="t-in chat-in"
            onSubmit={(e) => {
              e.preventDefault();
              void send();
            }}
          >
            <label className="sr" htmlFor="agent-text">
              {t.window.placeholder}
            </label>
            <textarea
              id="agent-text"
              rows={1}
              disabled={!model}
              placeholder={t.window.placeholder}
              value={text}
              maxLength={4096}
              onChange={(e) => edit(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  void send();
                }
              }}
            />
            <AddPicture id="agent-picture" disabled onFiles={() => {}} />
            <button
              className="chat-send"
              type="submit"
              aria-label={t.window.chat.send}
              title={t.window.chat.send}
              disabled={!model || !text.trim() || sending}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d={SEND_ICON} />
              </svg>
            </button>
          </form>
        </>
      )}
      {failed && (
        <p role="status" className="agent-note">
          {labels.agentError}
        </p>
      )}
    </AgentWindowLayout>
  );
}

export async function mountWindow(
  options: Options,
  signal: AbortSignal,
  camera: Camera,
  initialScale: number,
  initial: View | null,
) {
  let t = await loadMessages(options.language);
  signal.throwIfAborted();
  const root = createRoot(el('agent-mount'));
  let open: () => void;
  let setScale: (k: number) => void;
  function App({ opts, words }: { opts: Options; words: Messages }) {
    const [mode, setMode] = useState<Mode>('open');
    const [scale, report] = useState(initialScale);
    setScale = report;
    open = () => setMode('open');
    return (
      <LanguageContext.Provider
        value={{
          language: opts.language,
          dir: document.dir === 'rtl' ? 'rtl' : 'ltr',
          t: words,
          setLanguage: () => {},
        }}
      >
        <Navigation options={opts} camera={camera} scale={scale} />
        <Conversation options={opts} mode={mode} setMode={setMode} initial={initial} />
      </LanguageContext.Provider>
    );
  }
  const render = () => root.render(<App opts={options} words={t} />);
  flushSync(render);
  signal.addEventListener('abort', () => root.unmount(), { once: true });
  return {
    zoom: (value: number) => setScale(value),
    show: () => flushSync(() => open()),
    async translate(next: Options) {
      options = next;
      const loaded = await loadMessages(next.language);
      if (signal.aborted || options !== next) return;
      t = loaded;
      render();
    },
  };
}
