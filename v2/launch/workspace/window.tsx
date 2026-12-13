import workspaceRoutes from '../ui/workspace-routes.json';
import { awaitingReply, conversationModel, useConversation } from './use-conversation';
import { Fragment, lazy, Suspense, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { AgentWindowLayout, WordButton } from '../../../apps/web/src/screens/AgentWindowLayout';
import { Navigation, type Camera } from './navigation';
import type { ConnectionEditor } from './subscriptions/Screen';
import { PanelFrame } from '../../../apps/web/src/ui/SidePanels';
import { ChatComposer } from '../../../apps/web/src/ui/ChatComposer';
import { Markdown } from '../../../apps/web/src/ui/Markdown';
import { ChatEntry, ChatSteps, ChatFooter, ChatState } from '../../../apps/web/src/ui/AgentChat';
import { useChatScroll } from '../../../apps/web/src/ui/chat-scroll';
import {
  CARD_ICON,
  CHAT_ICON,
  INBOX_ICON,
  NOTEBOOK_ICON,
  TERMINAL_ICON,
} from '../../../apps/web/src/ui/agent-window-icons';
import { SectionGlyph } from '../../../apps/web/src/ui/shell-glyphs';
import { LanguageContext, loadMessages, useT } from '../../../apps/web/src/i18n';
import type { Language } from '../../../apps/web/src/i18n/plural';
import type { Messages } from '../../../apps/web/src/i18n/en';
import { agentIdentity } from './agent-identity';
import { ConfirmDialog } from './subscriptions/ConfirmAction';
import { choiceLabel, type EndpointChoice } from './subscriptions/assign';

export async function mountLoginTerminal(id: string, signal: AbortSignal, labels: Record<string, string>, done: () => void) {
  if (signal.aborted) return;
  const mod = await import('./login-terminal');
  if (!signal.aborted) mod.mountLoginTerminal(id, signal, labels, done);
}

const TrackerScreen = lazy(() => import('./tracker/Screen'));
const Subscriptions = lazy(() => import('./subscriptions/Screen'));
const Inbox = lazy(() => import('../../../apps/web/src/ui/Inbox').then((m) => ({ default: m.Inbox })));
type Agent = { id: string; name: string; department?: string; model?: string; effort?: string; busy?: boolean };
const orchestrator = { id: 'orchestrator', name: 'Orchestrator' };
const Terminal = lazy(() =>
  import('../../../apps/web/src/ui/AgentTerminal').then((m) => ({ default: m.AgentTerminal })),
);
const el = (id: string) => document.getElementById(id)!;
type Options = {
  page: string;
  remote?: boolean;
  departments: string[];
  company: { name: string; buildings?: string[] };
  pack: { id: string; surface?: string; opening?: Record<string, string>; agentNames?: Record<string, string[]> };
  language: Language;
  labels: Record<string, string>;
  logout: () => Promise<void>;
  connectionEditor: ConnectionEditor;
};
type Mode = 'initial' | 'open' | 'minimized' | 'closed';

function ModelChoice({
  labels,
  models,
  endpointChoices,
  current,
  disabled,
  onPick,
  agentName,
}: {
  labels: Record<string, string>;
  models: { id: string; name: string }[];
  current: string;
  disabled: boolean;
  onPick: (id: string) => void;
  agentName: string;
  endpointChoices?: Record<string,EndpointChoice>;
}) {
  const t = useT();
  const [pending, setPending] = useState<{ id: string; version?: string } | null>(null);
  const target = pending && pending.version === endpointChoices?.[pending.id]?.version ? models.find((m) => m.id === pending.id) : undefined;
  const previous = models.find((m) => m.id === current);
  useEffect(() => {
    if (pending && (!target || disabled)) setPending(null);
  }, [pending, target, disabled]);
  return (
    <>
      <label>
        {labels.replyModel}
        <select
          id="agent-model"
          value={current}
          disabled={disabled}
          onChange={(e) => { const id = e.currentTarget.value; setPending({ id, version: endpointChoices?.[id]?.version }); }}
        >
          {!current && <option value="" disabled>{labels.replyModel}</option>}
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {choiceLabel(labels[m.id] || m.name, endpointChoices?.[m.id])}
            </option>
          ))}
        </select>
      </label>
      {target && target.id !== current && (
        <ConfirmDialog
          portal
          heading={agentName + ' \u00b7 ' + labels.replyModel}
          label={t.common.save}
          detail={(previous ? choiceLabel(labels[previous.id] || previous.name, endpointChoices?.[previous.id]) : '') + (previous ? ' \u2192 ' : '') + choiceLabel(labels[target.id] || target.name, endpointChoices?.[target.id])}
          disabled={disabled}
          onCancel={() => setPending(null)}
          onConfirm={() => {
            setPending(null);
            if (!disabled) onPick(target.id);
          }}
        />
      )}
    </>
  );
}

function describe(agent: Agent, opts: Options) {
  const identity = agentIdentity(agent, opts.pack, opts.language);
  const group = opts.company.buildings
    ? opts.departments[opts.company.buildings.indexOf(agent.department || '')] || agent.department || undefined
    : agent.department || undefined;
  const role = agent.id === 'orchestrator'
    ? opts.labels.orchestrator
    : agent.department && agent.id === 'head-' + agent.department && group && opts.labels.headOf
      ? opts.labels.headOf.replace('{department}', group)
      : undefined;
  return { ...agent, ...identity, group, role };
}

function agentTitle(a: Agent, opts: Options) {
  const d = describe(a, opts);
  return d.role && d.role !== d.name ? d.name + ' ' + d.role : d.name;
}

function Conversation({
  agent,
  agents,
  changeAgent,
  options,
  mode,
  setMode,
}: {
  agent: Agent;
  agents: Agent[];
  changeAgent: (id: string) => void;
  options: Options;
  mode: Mode;
  setMode: (m: Mode) => void;
}) {
  const { labels } = options,
    t = useT(),
    box = useRef<HTMLElement>(null);
  const [terminal, setTerminal] = useState(false),
    [switching, setSwitching] = useState(false),
    [text, edit] = useState(''),
    [sending, setSending] = useState(false),
    [failed, fail] = useState(false);
  const base = '/api/agents/' + encodeURIComponent(agent.id);
  const path = !options.remote && agent.id === 'orchestrator' ? '/api/orchestrator' : base + '/conversation';
  const visible = mode === 'open';
  const { view, unavailable, confirmed, submit, refresh, chooseProvider } = useConversation(
    visible,
    path,
  );
  const unread = view?.inbox?.unread ?? 0;
  const retry = useRef<{ id: string; text: string; provider: string } | null>(null);
  const model = conversationModel(view);
  const activation = model ? view?.endpointChoices?.[model.id]?.version : undefined;
  const turns = view?.turns || [];
  const { log, onScroll } = useChatScroll(
    !terminal && visible,
    turns.map((v) => v.id + v.state + v.reply?.length).join('/'),
  );
  async function send() {
    const message = text.trim();
    if (sending || switching || !confirmed || !message || !model) return;
    if (retry.current?.text !== message || retry.current?.provider !== model.id)
      retry.current = {
        id: 'msg_' + Date.now().toString(16) + crypto.randomUUID().replaceAll('-', ''),
        text: message,
        provider: model.id,
      };
    setSending(true);
    try {
      await submit(retry.current);
      retry.current = null;
      edit((draft) => (draft.trim() === message ? '' : draft));
      fail(false);
    } catch {
      fail(true);
    } finally {
      setSending(false);
    }
  }
  if (mode === 'closed') return null;
  const hidden = mode === 'initial';
  const welcome = options.pack.opening?.[options.language] || options.pack.opening?.en || labels.welcome;
  const action = terminal ? t.window.showChat : t.window.showTerminal;
  const connect = (
    <a href={'#' + workspaceRoutes.subscriptions} className="btn small ghost">
      {t.shell.tabs.subscriptions}
    </a>
  );
  const connectAction = options.remote ? (
    <p className="agent-note">{labels.askOwner}</p>
  ) : (
    <div className="chat-connect">
      <a href={'#' + workspaceRoutes.subscriptions} className="btn">
        <SectionGlyph section="subscriptions" egypt={options.pack.surface === 'papyrus'} />
        {labels.plans}
      </a>
    </div>
  );
  async function switchProvider(id: string, close: () => void) {
    setSwitching(true);
    try {
      await chooseProvider(base, id);
      fail(false);
      close();
    } catch {
      fail(true);
    } finally {
      setSwitching(false);
    }
  }
  const settings = (close: () => void) => (
    <PanelFrame label={t.window.card} onClose={close}>
      <div className="model-card">
        {agents.length > 1 && (
          <label>
            {labels.agentName}
            <select value={agent.id} onChange={(e) => changeAgent(e.target.value)}>
              {agents.map((a) => (
                <option key={a.id} value={a.id}>
                  {nameOf(a)}
                </option>
              ))}
            </select>
          </label>
        )}
        <ModelChoice
          key={JSON.stringify([agent.id, view?.selectedProvider, model?.id])}
          labels={labels}
          models={view?.models ?? []}
          current={model?.id || ''}
          disabled={Boolean(options.remote || sending || switching || !confirmed || !view?.models.length)}
          onPick={(id) => void switchProvider(id, close)}
          agentName={title}
          endpointChoices={view?.endpointChoices}
        />
        {!options.remote && connect}
      </div>
    </PanelFrame>
  );
  const nameOf = (a: Agent) => agentTitle(a, options);
  const title = nameOf(agent);
  const layout = (
    <AgentWindowLayout
      id="agent-window"
      title={title}
      terminal={terminal}
      box={box}
      onClose={() => setMode('closed')}
      place={{
        minimized: mode === 'minimized',
        dock: el('agent-dock'),
        onMinimize: () => setMode('minimized'),
        onRestore: () => setMode('open'),
      }}
      toolbar={
        !options.remote && (
          <WordButton
            id={terminal ? 'chat-tab' : 'terminal-tab'}
            label={action}
            icon={terminal ? CHAT_ICON : TERMINAL_ICON}
            both
            onClick={() => {
              setTerminal(!terminal);
              fail(false);
              refresh();
            }}
          />
        )
      }
      panels={[
        {
          id: 'inbox',
          label: t.agentInbox.panel,
          icon: INBOX_ICON,
          count: { n: unread, label: t.agentInbox.button(unread) },
          render: (close) => (
            <Suspense fallback={null}>
              <Inbox
                agentId={agent.id}
                liveId={agent.id}
                hasDepartment={Boolean(agent.department)}
                deliveryNote={labels.pullMail}
                revision={(view?.inbox?.total ?? 0) + '/' + unread}
                onClose={close}
                onUnread={(n) => {
                  if (n !== unread) refresh();
                }}
              />
            </Suspense>
          ),
        },
        { id: 'notebook', label: t.window.notebook, icon: NOTEBOOK_ICON, disabled: true, render: () => null },
        { id: 'card', label: t.window.card, icon: CARD_ICON, render: settings },
      ]}
    >
      {terminal ? (
        model ? (
          <Suspense fallback={<div className="t-load">{labels.openingAgent}</div>}>
            <Terminal
              key={JSON.stringify([model.id, activation])}
              path={
                (agent.id === 'orchestrator' ? '/api/orchestrator' : base) +
                '/terminal?provider=' +
                encodeURIComponent(model.id) +
                (activation ? '&activation='+encodeURIComponent(activation) : '')
              }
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
            <div className="t-line">
              <ChatEntry side="agent" who={title}>
                {agent.id === 'orchestrator' ? (
                  <>
                    {view?.companyGoal ? (
                      <>
                        <b>{t.goalWorkspace.company}</b> · {view.companyGoal.title}
                      </>
                    ) : (
                      welcome
                    )}{' '}
                    <a className="t-link" href={'#' + workspaceRoutes.tasks}>
                      {t.goalWorkspace.openTracker}
                    </a>
                  </>
                ) : (
                  title
                )}
              </ChatEntry>
            </div>
            {turns.map((turn) => (
              <Fragment key={turn.id}>
                <div className="t-line">
                  <ChatEntry side="person" who={labels.you} at={turn.at ? new Date(turn.at).toISOString() : undefined}>
                    <div className="chat-text">{turn.text}</div>
                  </ChatEntry>
                </div>
                {turn.steps?.length ? (
                  <ChatSteps count={turn.steps.length}>
                    {turn.steps.map((name, i) => (
                      <div className="t-line" key={i}>
                        {name}
                      </div>
                    ))}
                  </ChatSteps>
                ) : null}
                <div className="t-line">
                  <ChatEntry
                    side="agent"
                    who={title}
                    at={turn.replyAt ? new Date(turn.replyAt).toISOString() : undefined}
                  >
                    {turn.reply ? (
                      <Markdown text={turn.reply} />
                    ) : awaitingReply(turn) ? (
                      labels.waitingReply
                    ) : (
                      turn.state === 'interrupted' ? labels.agentInterrupted : labels.agentError
                    )}
                    {turn.reply && (turn.state === 'failed' || turn.state === 'interrupted') && (
                      <p>{turn.state === 'interrupted' ? labels.agentInterrupted : labels.agentError}</p>
                    )}
                  </ChatEntry>
                </div>
              </Fragment>
            ))}
            {!model && view && connectAction}
          </div>
          {model && (
            <ChatState
              state={{
                busy: turns.some((turn) => turn.state === 'running'),
                queued: turns.filter((turn) => turn.state === 'queued').length,
              }}
              idle={t.window.chat.readyForMessage}
            />
          )}
          <ChatComposer
            id="agent-compose"
            pictureId="agent-picture"
            canSend={Boolean(model && confirmed && !sending && !switching)}
            send={send}
            field={{
              id: 'agent-text',
              value: text,
              maxLength: 4096,
              placeholder: t.window.placeholder,
              disabled: !confirmed || !model,
              onChange: (e) => edit(e.target.value),
            }}
          />
        </>
      )}
      <ChatFooter where={model ? labels[model.id] || model.name : undefined} chat={!terminal} />
      {(failed || unavailable) && (
        <p role="status" className="agent-note">
          {labels.agentError}
        </p>
      )}
    </AgentWindowLayout>
  );
  return <div hidden={hidden}>{layout}</div>;
}

export async function mountWindow(options: Options, signal: AbortSignal, camera: Camera, initialScale: number) {
  let t = await loadMessages(options.language);
  signal.throwIfAborted();
  const root = createRoot(el('agent-mount'));
  let open: () => void;
  let setScale: (k: number) => void;
  function App({ opts, words }: { opts: Options; words: Messages }) {
    const [mode, setMode] = useState<Mode>('initial');
    const effective = mode === 'initial' && opts.page === workspaceRoutes.map ? 'open' : mode;
    const [scale, report] = useState(initialScale);
    const [agents, setAgents] = useState<Agent[]>(opts.remote ? [] : [orchestrator]);
    const [selected, setSelected] = useState('');
    const [teamFailed, setTeamFailed] = useState(false);
    const [attempt, retry] = useState(0);
    useEffect(() => {
      const controller = new AbortController();
      fetch('/api/team', { signal: controller.signal })
        .then(async (r) => {
          if (!r.ok) throw Error();
          const team = await r.json();
          if (!controller.signal.aborted) {
            setAgents(team.agents);
            setTeamFailed(false);
          }
        })
        .catch(() => {
          if (!controller.signal.aborted) setTeamFailed(true);
        });
      return () => controller.abort();
    }, [opts.page, attempt]);
    const current = selected ? agents.find((a) => a.id === selected) : agents[0];
    useEffect(() => {
      const button = el('open-agent');
      button.hidden = !current;
      button.textContent = current ? agentTitle(current, opts) : '';
    }, [current, opts]);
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
        {opts.page === workspaceRoutes.subscriptions && !opts.remote && (
          <Suspense fallback={null}>
            <Subscriptions editor={opts.connectionEditor} labels={opts.labels} onAgent={(id) => { setSelected(id); setMode('open'); }} describeAgent={(a) => describe(a, opts)} />
          </Suspense>
        )}
        {opts.page === workspaceRoutes.tasks && (
          <Suspense
            fallback={
              <p className="workspace-sheet" role="status">
                {words.goalWorkspace.loading}
              </p>
            }
          >
            <TrackerScreen remote={Boolean(opts.remote)} providerNames={opts.labels} />
          </Suspense>
        )}
        {teamFailed && (
          <button className="workspace-agent-picker hud" onClick={() => retry((n) => n + 1)}>
            {opts.labels.retry}
          </button>
        )}
        {current && (
          <Conversation
            key={current.id}
            agent={current}
            agents={agents}
            changeAgent={setSelected}
            options={opts}
            mode={effective}
            setMode={setMode}
          />
        )}
      </LanguageContext.Provider>
    );
  }
  const render = () => root.render(<App opts={options} words={t} />);
  flushSync(render);
  signal.addEventListener('abort', () => root.unmount(), { once: true });
  return {
    zoom: (value: number) => setScale(value),
    show: () => flushSync(() => open()),
    async update(next: Options) {
      options = next;
      const loaded = await loadMessages(next.language);
      if (signal.aborted || options !== next) return;
      t = loaded;
      render();
    },
  };
}
