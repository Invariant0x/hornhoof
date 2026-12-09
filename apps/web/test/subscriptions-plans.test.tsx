import { act, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Subscriptions } from '../src/screens/Subscriptions';
import type { SubView } from '../src/types';
import { armor, Decrypter, generateX25519Identity, identityToRecipient } from 'age-encryption';
import { ME, MACHINE, mockApi, SUBS, withKey } from './api-mock';
import { decl } from './css';
import { fakeStream } from './fake-stream';
import { tabSeen } from './tab-seen';
import { commandCode } from './command-code';
import { waitFor, userEvent, COMMAND, lists, rowOf, openAll, planTab, allTabs, fact } from './subscriptions-helpers';

vi.mock('../src/ui/AgentTerminal', () => ({
  AgentTerminal: ({ path }: { path: string }) => <div data-testid="live-terminal" data-path={path} />,
}));

afterEach(() => localStorage.clear());

describe('subscription search and filters', () => {
  it('searches agents and machines without closing matching cards, then clears the query', async () => {
    lists();
    render(<Subscriptions me={ME} />);
    expect(await waitFor(() => screen.getByText('4 subscriptions'))).toBeInTheDocument();
    const search = screen.getByRole('searchbox', { name: 'Search' });
    await userEvent.click(screen.getByRole('button', { name: 'Open the card of Claude' }));
    await userEvent.type(search, 'bRuNo');
    expect(screen.getByText('Showing 1 of 4')).toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'Claude, Ivan' })).toBeInTheDocument();
    await userEvent.clear(search);
    await userEvent.type(search, 'dev-laptop');
    expect(screen.getByText('Showing 2 of 4')).toBeInTheDocument();
    await userEvent.clear(search);
    await userEvent.type(search, 'missing');
    expect(screen.getByText('Nothing matches. Change the search or clear the filters.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(screen.getByText('4 subscriptions')).toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'Claude, Ivan' })).toBeInTheDocument();
  });
  it('widens providers in one group and combines provider, owner and status filters', async () => {
    lists({ 'GET /api/subscriptions': [200, { subscriptions: [SUBS[0]!, SUBS[1]!, { ...SUBS[2]!, owner: { id: 'p2', name: 'Maria' } }, SUBS[3]!] }] });
    render(<Subscriptions me={ME} />);
    await waitFor(() => screen.getByRole('table'));
    const provider = screen.getByRole('group', { name: 'Provider' });
    await userEvent.click(within(provider).getByRole('button', { name: /Claude.*2/ }));
    expect(screen.getByText('Showing 2 of 4')).toBeInTheDocument();
    await userEvent.click(within(provider).getByRole('button', { name: /Codex.*1/ }));
    expect(screen.getByText('Showing 3 of 4')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('group', { name: 'Owner' })).getByRole('button', { name: /^Ivan/ }));
    await userEvent.click(within(screen.getByRole('group', { name: 'Status' })).getByRole('button', { name: /^Sign-in needed/ }));
    expect(screen.getByText('Showing 1 of 4')).toBeInTheDocument();
    expect(screen.getByRole('row', { name: 'Codex' })).toBeInTheDocument();
  });

  it('searches key endings, tiers, account addresses and where the plan serves', async () => {
    lists({ 'GET /api/subscriptions': [200, { subscriptions: [{ ...SUBS[0]!, tier: 'max', accounts: [{ nodeId: 'n1', hostname: 'dev-laptop', tier: 'max', email: 'private@acme.com' }], place: { kind: 'department', id: 'd1', name: 'Marketing' } }, SUBS[3]!] }] });
    render(<Subscriptions me={ME} />);
    await waitFor(() => screen.getByRole('table'));
    const search = screen.getByRole('searchbox');
    for (const query of ['9f3a', 'max', 'private@acme.com', 'Marketing']) {
      await userEvent.clear(search);
      await userEvent.type(search, query);
      expect(screen.getByText('Showing 1 of 2')).toBeInTheDocument();
    }
    expect(screen.queryByRole('group', { name: 'Provider' })).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Owner' })).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Status' })).not.toBeInTheDocument();
  });
});

describe('signing in to plans', () => {
  const NODE = '7d1c6a52-2f4e-4c4b-9f55-0d7a3c1e9b10';
  const LAPTOP = { id: 'm3', hostname: 'dev-notebook', status: 'ready' as const, online: true };
  const claude = SUBS[0]!;
  const codex = SUBS[1]!;
  const only = (...subs: typeof SUBS) => ({ 'GET /api/subscriptions': [200, { subscriptions: subs }] as [number, unknown] });
  /* A plan's account, in the Settings tab of its card (#2223). */
  const account = (name: string) => within(planTab(rowOf(name), 'Settings')).getByRole('region', { name: 'Account' });
  const signIn = (name: string) => fact(account(name), 'Sign-in');

  it('says a plan signed in once works on all machines', async () => {
    mockApi(only({ ...claude, signedInOnce: true, machines: [MACHINE, LAPTOP, { ...LAPTOP, id: 'm4', hostname: 'work-tower', online: false }] }));
    render(<Subscriptions me={ME} />);
    await openAll();
    expect(signIn('Claude')).toContain('All machines');
  });

  it('says a plan signed in on its machine by hand runs only there', async () => {
    mockApi(only(claude));
    render(<Subscriptions me={ME} />);
    await openAll();
    expect(signIn('Claude')).toContain('Signed in on dev-laptop only');
    expect(signIn('Claude')).not.toContain('All machines');
  });

  it('says a Codex plan signed in once runs on one machine at a time, and on which', async () => {
    mockApi(only({ ...codex, status: 'ready', signedInOnce: true, leaseMachine: 'dev-notebook', machines: [MACHINE, LAPTOP] }));
    render(<Subscriptions me={ME} />);
    await openAll();
    expect(signIn('Codex')).toContain('All machines');
    expect(within(account('Codex')).getByText('Codex runs on one machine at a time; now on dev-notebook')).toBeInTheDocument();
  });

  it('names the tier each plan runs on, and what a free Codex plan cannot do', async () => {
    const free = { ...codex, status: 'ready' as const, tier: 'free', accounts: [{ nodeId: NODE, hostname: 'dev-laptop', tier: 'free' }] };
    mockApi(only({ ...claude, signedInOnce: true }, free));
    render(<Subscriptions me={ME} />);
    await openAll();
    expect(within(account('Claude')).getByText('Claude, one-year sign-in')).toBeInTheDocument();
    expect(within(account('Codex')).getByText('Codex, Free: newer models need Plus or Pro')).toBeInTheDocument();
  });

  it('names a paid tier, and says when machines of one plan are signed in to different accounts', async () => {
    const pro = { ...codex, status: 'ready' as const, tier: 'pro', accounts: [{ nodeId: NODE, hostname: 'dev-laptop', tier: 'pro', email: 'ivan@acme.com' }] };
    const accounts = [
      { nodeId: NODE, hostname: 'dev-laptop', tier: 'max', email: 'ivan@acme.com' },
      { nodeId: 'n2', hostname: 'dev-notebook', tier: 'pro', email: 'ivan@acme.example' },
    ];
    mockApi(only({ ...claude, machines: [MACHINE, LAPTOP], accounts, accountsDiffer: true }, pro));
    render(<Subscriptions me={ME} />);
    await openAll();
    expect(within(account('Codex')).getByText('Codex, Pro')).toBeInTheDocument();
    expect(within(account('Claude')).getByText('dev-laptop and dev-notebook are signed in to different accounts')).toBeInTheDocument();
  });

  it("signs a plan in again with another account in a terminal on the owner's machine, and closes it once signed in", async () => {
    const stream = fakeStream();
    const calls = mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only({ ...claude, signedInOnce: true }), 'POST /api/subscriptions/s-claude/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    allTabs('Settings');
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Claude with another account' })));
    expect(calls.find(c => c.method === 'POST')).toEqual({ method: 'POST', path: '/api/subscriptions/s-claude/signin', body: { fresh: true } });
    expect(await waitFor(() => screen.getByRole('heading', { name: 'Signing in on dev-laptop' }))).toBeInTheDocument();
    expect(screen.getByTestId('live-terminal')).toHaveAttribute('data-path', `/api/subscriptions/s-claude/signin/terminal?nodeId=${NODE}`);
    /* The person finishes on the provider's page, in another tab: this one keeps hearing, hidden as it is. */
    const see = tabSeen();
    see('hidden');
    expect(stream.sources().at(-1)!.closed).toBe(false);
    /* Another plan's or machine's sign-in leaves this one open. */
    stream.send({ type: 'subscription.signin', subscriptionId: 's-codex', nodeId: NODE, ok: true, error: null, owner: 'p1' });
    expect(screen.getByRole('heading', { name: 'Signing in on dev-laptop' })).toBeInTheDocument();
    stream.send({ type: 'subscription.signin', subscriptionId: 's-claude', nodeId: NODE, ok: true, error: null, owner: 'p1' });
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Signing in on dev-laptop' })).not.toBeInTheDocument());
    expect(screen.queryByTestId('live-terminal')).not.toBeInTheDocument();
  });

  it('signs in a plan that waits for its login, and says in plain words when the sign-in fails', async () => {
    const stream = fakeStream();
    const calls = mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only(codex), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Codex' })));
    expect(calls.find(c => c.method === 'POST')!.body).toEqual({ fresh: false });
    await waitFor(() => screen.getByRole('heading', { name: 'Signing in on dev-laptop' }));
    stream.send({ type: 'subscription.signin', subscriptionId: 's-codex', nodeId: NODE, ok: false, error: 'tmux: lost server', owner: 'p1' });
    /* Under the plan's row, as a test's result is. */
    expect(await waitFor(() => screen.getByText('The sign-in did not finish, so nothing changed. Try again.'))).toBeInTheDocument();
    expect(screen.queryByTestId('live-terminal')).not.toBeInTheDocument();
  });

  it('says under the plan why a sign-in ended early: its code and what its program said last', async () => {
    const stream = fakeStream();
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only(codex), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    await userEvent.click(await screen.findByRole('button', { name: 'Sign in to Codex' }));
    await screen.findByRole('heading', { name: 'Signing in on dev-laptop' });
    const line = 'Error: claude native binary not installed. Either postinstall did not run ... or the platform-native optional dependency was not downloaded (--omit=optional)';
    stream.send({ type: 'subscription.signin', subscriptionId: 's-codex', nodeId: NODE, ok: false, error: 'The sign-in ended before it finished, so nothing changed.', code: 1, line, owner: 'p1' });
    expect(await screen.findByText(`The sign-in ended with code 1, so nothing changed. The program said: ${line}`)).toBeInTheDocument();
    expect(screen.queryByText('The sign-in ended before it finished, so nothing changed.')).not.toBeInTheDocument();
  });

  it('brings the sign-in window into view when it opens, below a long card', async () => {
    const shown: Element[] = [];
    const before = Element.prototype.scrollIntoView;
    /* As Chromium's does, it gives back a promise. */
    Element.prototype.scrollIntoView = function (this: Element) { shown.push(this); return Promise.resolve() as unknown as void; };
    onTestFinished(() => void (Element.prototype.scrollIntoView = before));
    fakeStream();
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only({ ...codex, status: 'ready', machines: [MACHINE] }), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }], 'POST /api/subscriptions/s-codex/signin/stop': [204] });
    render(<Subscriptions me={ME} />);
    await openAll();
    allTabs('Settings');
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Codex' })));
    const heading = await waitFor(() => screen.getByRole('heading', { name: 'Signing in on dev-laptop' }));
    await waitFor(() => expect(shown.some(node => node.contains(heading))).toBe(true));
    /* Closing it must not trip over what scrolling gave back. */
    await userEvent.click(screen.getByRole('button', { name: 'Stop the sign-in' }));
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Signing in on dev-laptop' })).not.toBeInTheDocument());
  });

  it('says what to do when the machine could not install the program to sign in with', async () => {
    const stream = fakeStream();
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only(codex), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Codex' })));
    await waitFor(() => screen.getByRole('heading', { name: 'Signing in on dev-laptop' }));
    stream.send({ type: 'subscription.signin', subscriptionId: 's-codex', nodeId: NODE, ok: false, error: 'The program could not be installed on this machine, so nothing changed.', owner: 'p1' });
    expect(await waitFor(() => screen.getByText("The program could not be installed on this machine, so nothing changed. Check the machine's internet connection and free disk space, then try again."))).toBeInTheDocument();
  });

  it('stops a sign-in half way', async () => {
    fakeStream();
    const calls = mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only(codex), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }], 'POST /api/subscriptions/s-codex/signin/stop': [204] });
    render(<Subscriptions me={ME} />);
    await openAll();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Codex' })));
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Stop the sign-in' })));
    expect(calls.find(c => c.path.endsWith('/signin/stop'))).toEqual({ method: 'POST', path: '/api/subscriptions/s-codex/signin/stop', body: { nodeId: NODE } });
    expect(screen.queryByTestId('live-terminal')).not.toBeInTheDocument();
  });

  /* A server that names no machine or gives no command, or gives them in another shape, gets the plain words, and no
     command box. */
  it.each([
    ['no details', undefined],
    ['no machines', { command: 'curl -fsSL https://hq.acme.com/install.sh | bash' }],
    ['no command', { machines: ['dev-laptop'] }],
    ['machines that are not a list', { machines: 'dev-laptop', command: 'curl -fsSL https://hq.acme.com/install.sh | bash' }],
    ['a command that is not text', { machines: ['dev-laptop'], command: { text: 'curl -fsSL https://hq.acme.com/install.sh | bash' } }],
  ])('says under the plan, in plain words, why a sign-in cannot start, instead of at the top of the page, with %s', async (_, details) => {
    const ready = { ...codex, status: 'ready' as const, machines: [MACHINE] };
    const unsupported = { error: { code: 'conflict', message: 'The machine of this plan is online, but its node cannot run the sign-in.', reason: 'signin_unsupported', ...(details ? { details } : {}) } };
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }], ...only(ready, SUBS[0]!), 'POST /api/subscriptions/s-codex/signin': [409, unsupported] });
    render(<Subscriptions me={ME} />);
    await openAll();
    allTabs('Settings');
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Sign in to Codex' })));
    const card = screen.getByRole('article', { name: 'Codex, Ivan' });
    const words = 'The machine is online, but its node cannot sign in from Hornhoof yet. Update the nodes on that machine, then try again.';
    expect(await waitFor(() => within(card).getByText(words))).toBeInTheDocument();
    expect(within(card).queryByRole('button', { name: 'Copy' })).not.toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(within(card).getByRole('button', { name: 'Sign in to Codex' })).toBeInTheDocument();
    /* Under the plan whose button was pressed alone. */
    expect(within(screen.getByRole('article', { name: 'Claude, Ivan' })).queryByText(words)).not.toBeInTheDocument();
  });

  it.each([
    ['en', 'Sign in to Codex', 'The nodes on dev-laptop are older than the sign-in from Hornhoof needs. To update them, run this command in a terminal on dev-laptop, then sign in again.', 'Copy', 'It moves the Hornhoof nodes on that machine to the new build and keeps their sign-ins and files.'],
    ['ru', 'Войти в Codex', 'Ноды на dev-laptop старше, чем нужно для входа из Hornhoof. Чтобы обновить их, выполните эту команду в терминале на dev-laptop, затем войдите снова.', 'Копировать', 'Она переводит ноды Hornhoof на этой машине на новую сборку, а их вход и файлы сохраняет.'],
  ])('names the machine whose nodes are too old for the sign-in, with the command that updates them to copy, in %s', async (language, signIn, text, copy, trust) => {
    localStorage.setItem('hh-lang', language);
    const update = 'curl -fsSL https://hq.acme.com/install.sh | bash';
    const old = { error: { code: 'conflict', message: 'The nodes on dev-laptop are older than the sign-in from Hornhoof needs.', reason: 'signin_unsupported', details: { machines: ['dev-laptop'], command: update } } };
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }], ...only({ ...codex, status: 'ready' as const, machines: [MACHINE] }), 'POST /api/subscriptions/s-codex/signin': [409, old] });
    const copied: string[] = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: vi.fn((t: string) => { copied.push(t); return Promise.resolve(); }) } });
    render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
    await openAll();
    allTabs(language === 'en' ? 'Settings' : 'Настройки');
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: signIn })));
    const card = screen.getByRole('article', { name: 'Codex, Ivan' });
    expect(await waitFor(() => within(card).getByText(text))).toBeInTheDocument();
    expect(within(card).getByText(commandCode(update))).toBeInTheDocument();
    expect(within(card).getByText(trust)).toBeInTheDocument();
    await userEvent.click(within(card).getAllByRole('button', { name: copy })[0]!);
    expect(copied).toEqual([update]);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    /* The next try starts clean: the note and its command go once the sign-in starts. */
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }], ...only({ ...codex, status: 'ready' as const, machines: [MACHINE] }), 'POST /api/subscriptions/s-codex/signin': [200, { nodeId: NODE, hostname: 'dev-laptop' }] });
    await userEvent.click(within(card).getByRole('button', { name: signIn }));
    await waitFor(() => expect(within(card).queryByText(commandCode(update))).not.toBeInTheDocument());
  });

  it('says in Russian that no machine of the plan is online to sign in on', async () => {
    localStorage.setItem('hh-lang', 'ru');
    const ready = { ...codex, status: 'ready' as const, machines: [MACHINE] };
    const offline = { error: { code: 'conflict', message: 'No machine of this plan is online.', reason: 'no_node_online' } };
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],  ...only(ready), 'POST /api/subscriptions/s-codex/signin': [409, offline] });
    render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
    await openAll();
    allTabs('Настройки');
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Войти в Codex' })));
    const card = screen.getByRole('article', { name: 'Codex, Ivan' });
    expect(await waitFor(() => within(card).getByText('Ни одна машина этой подписки не в сети. Включите одну из них и попробуйте еще раз.'))).toBeInTheDocument();
  });

  it('offers no sign-in for a plan of another person, or one with no machine online', async () => {
    mockApi(only({ ...codex, owner: { id: 'p4', name: 'Oleg' } }, { ...claude, online: false, machines: [{ ...MACHINE, online: false }] }));
    render(<Subscriptions me={ME} />);
    await openAll();
    rowOf('Codex');
    expect(screen.queryByRole('button', { name: /^Sign in to / })).not.toBeInTheDocument();
    allTabs('Settings');
    expect(screen.queryByRole('button', { name: /^Sign in to / })).not.toBeInTheDocument();
  });

  it('seals a pasted Kimi key in the browser for each machine of the plan, so Hornhoof never sees it', async () => {
    const identity = await generateX25519Identity();
    const KEY = 'sk-kimi-7Hq2xP9wLm4Zr8Tv';
    const kimi = { ...SUBS[2]!, status: 'needs_login' as const, online: true, machines: [{ ...MACHINE, status: 'needs_login' as const }] };
    const calls = mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }],
      ...only(kimi),
      'GET /api/subscriptions/s-kimi/recipients': [200, { version: 2, recipients: [{ nodeId: NODE, publicKey: await identityToRecipient(identity), hostname: 'dev-laptop' }] }],
      'POST /api/subscriptions/s-kimi/credential': [200, { stored: 1 }],
    });
    render(<Subscriptions me={ME} />);
    await openAll();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: 'Paste the key for Kimi' })));
    expect(screen.getByRole('link', { name: /Kimi/ })).toHaveAttribute('href', 'https://www.kimi.com/code/console');
    await userEvent.type(screen.getByLabelText('Kimi key'), KEY);
    await userEvent.click(screen.getByRole('button', { name: 'Connect key' }));
    await waitFor(() => expect(calls.find(c => c.path === '/api/subscriptions/s-kimi/credential')).toBeTruthy());
    const sent = calls.find(c => c.path === '/api/subscriptions/s-kimi/credential')!.body as { kind: string; version: number; envelopes: { nodeId: string; sealed: string }[] };
    expect(sent.kind).toBe('kimi_key');
    expect(sent.version).toBe(3);
    expect(sent.envelopes.map(e => e.nodeId)).toEqual([NODE]);
    const d = new Decrypter();
    d.addIdentity(identity);
    expect(await d.decrypt(armor.decode(sent.envelopes[0]!.sealed), 'text')).toBe(KEY);
    expect(JSON.stringify(calls)).not.toContain(KEY);
    await waitFor(() => expect(screen.queryByLabelText('Kimi key')).not.toBeInTheDocument());
  });

  it('says the sign-in lines in Russian', async () => {
    localStorage.setItem('hh-lang', 'ru');
    const free = { ...codex, status: 'ready' as const, tier: 'free', signedInOnce: true, leaseMachine: 'dev-laptop', accounts: [{ nodeId: NODE, hostname: 'dev-laptop', tier: 'free' }] };
    mockApi(only({ ...claude, signedInOnce: true, machines: [MACHINE, LAPTOP] }, free));
    render(
      <LanguageProvider>
        <Subscriptions me={ME} />
      </LanguageProvider>,
    );
    await openAll();
    const row = planTab(rowOf('Claude'), 'Настройки');
    expect(within(row).getByText('На всех машинах')).toBeInTheDocument();
    expect(within(row).getByText('Claude, вход на год')).toBeInTheDocument();
    expect(within(row).getByRole('button', { name: 'Войти в Claude с другим аккаунтом' })).toHaveTextContent('Войти в другой аккаунт');
    const other = planTab(rowOf('Codex'), 'Настройки');
    expect(within(other).getByText('Codex работает на одной машине за раз; сейчас на dev-laptop')).toBeInTheDocument();
    expect(within(other).getByText('Codex, Free: новым моделям нужен Plus или Pro')).toBeInTheDocument();
  });
});

/* A plan that cannot work yet says what to do in a block above its employees; its tabs stand as on any card (#2223). */
describe('the card of a plan that does not work', () => {
  const [claude, codex, kimi, key] = SUBS as [SubView, SubView, SubView, SubView];
  const UPDATE = 'curl -fsSL https://hq.acme.com/install.sh | bash';
  const OLD = { error: { code: 'conflict', message: 'The nodes on dev-laptop are older than the sign-in from Hornhoof needs.', reason: 'signin_unsupported', details: { machines: ['dev-laptop'], command: UPDATE } } };
  const OLD_TEXT = 'The nodes on dev-laptop are older than the sign-in from Hornhoof needs. To update them, run this command in a terminal on dev-laptop, then sign in again.';
  const only = (...subs: SubView[]) => ({ 'GET /api/nodes/commands': [200, { commands: [] }] as [number, unknown], 'GET /api/subscriptions': [200, { subscriptions: subs }] as [number, unknown] });
  const fix = (card: HTMLElement) => card.querySelector<HTMLElement>('.cb-lead > .cb-blocks > .cb-block');
  const title = (block: HTMLElement) => block.querySelector('h4')!.textContent;
  const lines = (block: HTMLElement) => [...block.querySelectorAll('.cb-line')].map(line => line.textContent);
  const buttons = (part: HTMLElement) => within(part).queryAllByRole('button').map(button => button.textContent);
  const accountButtons = (card: HTMLElement, tab = 'Settings') => [...planTab(card, tab).querySelectorAll('.cb-block:first-of-type .cb-head button')].map(button => button.textContent);
  const tabs = (card: HTMLElement) => within(card).getAllByRole('tab').map(tab => tab.getAttribute('aria-label') ?? tab.textContent);
  const show = async (name: string) => {
    await openAll();
    return screen.getByRole('article', { name });
  };
  /* The install command of a plan waiting for its machine, live for 21 more hours, its block at the top closed with Done. */
  const installFor = (sub: SubView) => ({ id: 'c'.repeat(64), kind: 'plans', subscriptionIds: [sub.id], dismissedSubscriptionIds: [sub.id], plans: [sub.label], machine: null, command: COMMAND, expiresAt: new Date(Date.now() + 21 * 3600_000 + 60_000).toISOString() });

  it('shows what a plan waiting for its sign-in needs in one block above its employees: why, where and Sign in', async () => {
    mockApi(only(codex));
    render(<Subscriptions me={ME} />);
    const card = await show('Codex, Ivan');
    expect(within(card).getAllByRole('tab')).toHaveLength(4);
    expect(within(card).getByRole('tab', { name: /^Employees 0, needs attention/ })).toHaveAttribute('aria-selected', 'true');
    const block = fix(card)!;
    expect(block).toHaveClass('wide');
    expect(title(block)).toBe('Sign in to keep working');
    expect(lines(block)).toEqual(['On dev-laptop. Only Ivan can sign in.', 'Sign in to Codex on dev-laptop with the Sign in button of this card. A sign-in in a browser or in the desktop app does not count.']);
    expect(buttons(block)).toEqual(['Sign in']);
    expect(within(block).getByRole('button')).toHaveClass('btn');
    /* Said once, in the block, and not in the card's head as well. */
    expect(within(card).getAllByText('On dev-laptop. Only Ivan can sign in.')).toHaveLength(1);
    expect(accountButtons(card)).toEqual(['Remove']);
    expect(fix(card)).toBeNull();
  });

  /* What only a working plan offers stays out of the card of one that does not work, as before its tabs (#2249): its
     settings set the turns alone, with no share for tasks, no fallback plans, no test, no edit and no orchestrator. */
  const working = /^(Run a test on |Edit |Use .+ for the orchestrator$)/;
  it.each([['Codex, Ivan', codex], ['Kimi, Ivan', kimi]])('sets only the turns of %s while it does not work', async (name, sub) => {
    mockApi(only(sub));
    render(<Subscriptions me={ME} />);
    const card = planTab(await show(name), 'Settings');
    /* Its block of tasks holds the field and Save alone, the field showing its turns and Save waiting for a change. */
    const tasks = within(card).getByRole('region', { name: 'Tasks' });
    const limit = within(tasks).getByRole('spinbutton', { name: /^Department turns per machine$/ });
    const save = within(tasks).getByRole('button', { name: /^Save$/ });
    expect([...tasks.querySelectorAll('input, select, textarea, button')]).toEqual([limit, save]);
    expect(limit).toHaveValue(4);
    expect(save).toBeDisabled();
    expect(within(card).queryByRole('combobox', { name: /^Share of / })).toBeNull();
    expect(within(card).queryByRole('region', { name: 'Fallback plans' })).toBeNull();
    expect(within(card).queryAllByRole('button', { name: working })).toEqual([]);
  });

  it.each([
    ['en', 'Sign in to keep working', 'Sign-in can be checked when the subscription reconnects on dev-laptop.', 'Remove', 'Settings'],
    ['ru', 'Войдите, чтобы работа шла дальше', 'Вход можно проверить, когда подписка снова подключится на dev-laptop.', 'Удалить', 'Настройки'],
  ])('says in %s that sign-in can be checked after the subscription reconnects, with no button but Remove in the settings', async (language, head, words, remove, settings) => {
    localStorage.setItem('hh-lang', language);
    mockApi(only({ ...codex, online: false, machines: [{ ...codex.machines[0]!, online: false }] }));
    render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
    const card = await show('Codex, Ivan');
    const block = fix(card)!;
    expect(title(block)).toBe(head);
    /* Where it waits, then what keeps it from working. */
    expect(lines(block)).toHaveLength(2);
    expect(lines(block)[1]).toBe(words);
    expect(buttons(block)).toEqual([]);
    expect(accountButtons(card, settings)).toEqual([remove]);
  });

  it('shows who has not run the command of a plan waiting for its machine, and Make a new command as wide as its words', async () => {
    mockApi(only(kimi));
    render(<Subscriptions me={ME} />);
    const card = await show('Kimi, Ivan');
    const block = fix(card)!;
    expect(title(block)).toBe('No machine');
    expect(lines(block)).toEqual(['Ivan has not run the install command yet.']);
    expect(buttons(block)).toEqual(['Make a new command']);
    expect(decl('.cb-body > :is(.act, .btn)', 'justify-self')).toBe('start');
    /* Its settings set its turns at once alone: what tasks may use of it waits until it works (#2249). */
    const tasks = within(planTab(card, 'Settings')).getByRole('region', { name: 'Tasks' });
    expect(within(tasks).queryByRole('combobox', { name: 'Share of Kimi for tasks' })).toBeNull();
    expect(within(tasks).getByRole('spinbutton', { name: 'Department turns per machine' })).toHaveValue(4);
    expect(within(tasks).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it.each([
    ['en', 'Ivan has not run the install command yet.', 'Valid for 21 more hours.', 'Copy',
      'The command works once. The nodes keep running in the background after the terminal is closed.'],
    ['ru', 'Владелец (Ivan) еще не выполнил команду установки.', 'Действует еще 21 ч.', 'Копировать',
      'Команда сработает один раз. Ноды продолжат работать в фоне и после закрытия терминала.'],
  ])('puts the install command of a plan waiting for its machine in its block, in %s', async (language, words, lifetime, copyName, background) => {
    localStorage.setItem('hh-lang', language);
    mockApi({ ...only(kimi), 'GET /api/nodes/commands': [200, { commands: [installFor(kimi)] }] });
    render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
    const card = await show('Kimi, Ivan');
    const block = fix(card)!;
    expect(lines(block)).toEqual([words]);
    const steps = await waitFor(() => within(block).getByRole('list'));
    expect(within(steps).getAllByRole('listitem')).toHaveLength(4);
    const currentStep = within(steps).getByRole('listitem', { current: 'step' });
    expect(currentStep).toBe(steps.firstElementChild);
    const commands = await waitFor(() => within(currentStep).getAllByRole('group'));
    const windows = `${withKey('powershell -ExecutionPolicy Bypass -c "& ([scriptblock]::Create((irm https://hq.acme.com/install.ps1))) --join CODE123')}"`;
    expect(commands).toHaveLength(2);
    for (const [index, group] of commands.entries()) {
      const code = within(group).getByRole('code');
      const copy = within(group).getByRole('button', { name: copyName });
      expect(code.textContent).toBe([withKey(COMMAND), windows][index]);
      expect(code.compareDocumentPosition(copy) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    /* The lifetime follows the steps. */
    for (const line of [lifetime, background]) expect(steps.compareDocumentPosition(within(block).getByText(line)) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(buttons(block)).toEqual([copyName, copyName]);
  });

  it("shows the plan of another person waiting for their machine without its install command: who alone", async () => {
    const maria = { ...kimi, owner: { id: 'p2', name: 'Maria' } };
    mockApi({ ...only(maria), 'GET /api/nodes/commands': [200, { commands: [installFor(maria)] }] });
    render(<Subscriptions me={ME} />);
    const card = await show('Kimi, Maria');
    expect(lines(fix(card)!)).toEqual(['Maria has not run the install command yet.']);
    expect(within(card).queryByText(commandCode(withKey(COMMAND)))).not.toBeInTheDocument();
    expect(buttons(fix(card)!)).toEqual([]);
    expect(accountButtons(card)).toEqual(['Remove']);
  });

  it("puts the block above a working plan's employees when its sign-in finds old nodes, until a reload", async () => {
    const ready = { ...codex, status: 'ready' as const, machines: [MACHINE] };
    mockApi({ ...only(ready), 'POST /api/subscriptions/s-codex/signin': [409, OLD] });
    const { unmount } = render(<Subscriptions me={ME} />);
    const card = await show('Codex, Ivan');
    expect(fix(card)).toBeNull();
    const account = within(planTab(card, 'Settings')).getByRole('region', { name: 'Account' });
    expect(within(card).getByRole('combobox', { name: 'Share of Codex for tasks' })).toBeInTheDocument();
    expect(within(card).getByRole('region', { name: 'Fallback plans' })).toBeInTheDocument();
    expect(within(card).getAllByRole('button', { name: working }).map(b => b.getAttribute('aria-label'))).toEqual(['Run a test on Codex', 'Use Codex for the orchestrator']);
    await userEvent.click(within(account).getByRole('button', { name: 'Sign in to Codex' }));
    /* Beside the button that was pressed, and above the employees. */
    await waitFor(() => expect(within(account).getByText(commandCode(UPDATE))).toBeInTheDocument());
    expect(within(account).getByText(OLD_TEXT)).toBeInTheDocument();
    const block = fix(planTab(card, 'Employees'))!;
    expect(title(block)).toBe('Sign in to keep working');
    expect(within(block).getByText(OLD_TEXT)).toBeInTheDocument();
    expect(within(block).getByText(commandCode(UPDATE))).toBeInTheDocument();
    expect(buttons(block)).toEqual(['Sign in', 'Copy', 'Copy']);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    /* Until its nodes are new enough the plan works no more: what only a working plan offers leaves its settings. */
    planTab(card, 'Settings');
    expect(within(card).queryByRole('combobox', { name: /^Share of / })).toBeNull();
    expect(within(card).queryByRole('region', { name: 'Fallback plans' })).toBeNull();
    expect(within(card).queryAllByRole('button', { name: working })).toEqual([]);
    /* The screen alone keeps it: opened again, the card is the working plan's. */
    unmount();
    render(<Subscriptions me={ME} />);
    const again = await show('Codex, Ivan');
    expect(fix(again)).toBeNull();
    expect(within(again).queryByText(commandCode(UPDATE))).not.toBeInTheDocument();
  });

  it('keeps the block while Sign in is asked again, and changes it only for the answer', async () => {
    let answer: (reply: [number, unknown]) => void = () => {};
    let asked = 0;
    mockApi({ ...only(codex), 'POST /api/subscriptions/s-codex/signin': () => (++asked === 1 ? [409, OLD] : new Promise(done => { answer = done; })) });
    render(<Subscriptions me={ME} />);
    const card = await show('Codex, Ivan');
    await userEvent.click(within(card).getByRole('button', { name: 'Sign in to Codex' }));
    await waitFor(() => expect(within(fix(card)!).getByText(commandCode(UPDATE))).toBeInTheDocument());
    await userEvent.click(within(card).getByRole('button', { name: 'Sign in to Codex' }));
    await waitFor(() => expect(asked).toBe(2));
    /* While the server has not answered, the card stays as it was. */
    expect(within(fix(card)!).getByText(commandCode(UPDATE))).toBeInTheDocument();
    act(() => answer([409, OLD]));
    await waitFor(() => expect(within(fix(card)!).getByText(commandCode(UPDATE))).toBeInTheDocument());
  });

  it('puts the old nodes and their command in place of the why, in the block of a plan waiting for its sign-in', async () => {
    mockApi({ ...only(codex), 'POST /api/subscriptions/s-codex/signin': [409, OLD] });
    render(<Subscriptions me={ME} />);
    const card = await show('Codex, Ivan');
    await userEvent.click(within(card).getByRole('button', { name: 'Sign in to Codex' }));
    await waitFor(() => expect(within(fix(card)!).getByText(OLD_TEXT)).toBeInTheDocument());
    expect(within(card).queryByText('On dev-laptop. Only Ivan can sign in.')).not.toBeInTheDocument();
    expect(buttons(fix(card)!)).toEqual(['Sign in', 'Copy', 'Copy']);
  });

  it.each([
    ['ready', claude],
    ['at its limit', { ...claude, limits: { status: 'rejected' as const, windows: [{ name: 'five_hour', utilization: 1, resetsAt: '2099-10-29T18:00:00.000Z' }] } }],
  ])('puts no block above the employees of a plan %s', async (_, sub) => {
    mockApi(only(sub));
    render(<Subscriptions me={ME} />);
    const card = await show('Claude, Ivan');
    expect(fix(card)).toBeNull();
    expect(card.querySelector('.cv-head .status')).toHaveTextContent(/^Online$/);
    expect(tabs(card)).toHaveLength(4);
  });

  it.each([
    ['with its machine offline', { ...claude, online: false, machines: [{ ...MACHINE, online: false }] }, 'Claude, Ivan'],
    ['of a key whose built-in node is offline', { ...key, online: false }, 'Anthropic key ending 9f3a, Ivan'],
  ])('says above the employees where a plan %s waits', async (_, sub, name) => {
    mockApi(only(sub));
    render(<Subscriptions me={ME} />);
    const card = await show(name);
    const block = fix(card)!;
    expect(title(block)).toBe('Offline');
    expect(lines(block)).toHaveLength(1);
    expect(card.querySelector('.cv-head .status')).toHaveTextContent(/^Offline$/);
  });

  it("asks before removing a key from its card, then sends DELETE", async () => {
    const calls = mockApi({ ...only(key), 'DELETE /api/subscriptions/s-key': [204] });
    render(<Subscriptions me={ME} />);
    const card = await show('Anthropic key ending 9f3a, Ivan');
    const account = within(planTab(card, 'Settings')).getByRole('region', { name: 'Account' });
    await userEvent.click(within(account).getByRole('button', { name: 'Remove Anthropic key ending 9f3a' }));
    expect(within(account).getByText('Remove Anthropic key ending 9f3a? The key is deleted from Hornhoof.')).toBeInTheDocument();
    await userEvent.click(within(account).getByRole('button', { name: 'Yes, remove' }));
    expect(calls.find(c => c.method === 'DELETE')).toEqual({ method: 'DELETE', path: '/api/subscriptions/s-key', body: undefined });
  });
});

describe('the forms that connect plans and keys', () => {
  const groupOf = (button: HTMLElement) => {
    const foot = button.parentElement!;
    expect(foot).toHaveClass('form-foot');
    return within(foot).getAllByRole('button');
  };

  it('offers each plan as a card with its mark, and says Preparing… on Show command, which comes before Cancel', async () => {
    let finish!: (reply: [number, unknown]) => void;
    lists({ 'POST /api/subscriptions/connect': () => new Promise(resolve => { finish = resolve; }) });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    await user.click(await waitFor(() => screen.getByRole('button', { name: 'Connect a subscription' })));
    expect(screen.getByRole('heading', { name: 'Connect subscriptions' })).toBeInTheDocument();
    const claude = screen.getByRole('checkbox', { name: 'Claude' });
    expect(claude.closest('label')!.querySelector('svg.pm')).not.toBeNull();
    await user.click(claude);
    const show = screen.getByRole('button', { name: 'Show command' });
    expect(groupOf(show)).toEqual([show, screen.getByRole('button', { name: 'Cancel' })]);
    await user.click(show);
    expect(show).toHaveAccessibleName('Preparing…');
    expect(show).toHaveAttribute('aria-busy', 'true');
    await act(async () => { finish([201, { subscriptions: [SUBS[0]], command: 'curl x' }]); });
  });

  it('asks for a key in the form grid, says Connecting… on Connect key, which comes before Cancel', async () => {
    let finish!: (reply: [number, unknown]) => void;
    const kimi = { ...SUBS[2]!, status: 'needs_login' as const, online: true, machines: [{ ...MACHINE, status: 'needs_login' as const }] };
    mockApi({ 'GET /api/nodes/commands': [200, { commands: [] }], 'GET /api/subscriptions': [200, { subscriptions: [kimi] }], 'GET /api/subscriptions/s-kimi/recipients': () => new Promise(resolve => { finish = resolve; }) });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    await user.click(await waitFor(() => screen.getByRole('button', { name: 'Paste the key for Kimi' })));
    const field = screen.getByLabelText('Kimi key');
    expect(field.closest('form')).toHaveClass('form-grid');
    expect(field).toHaveAccessibleDescription(/Stored encrypted and never shown again after saving\./);
    await user.type(field, 'sk-kimi-1');
    const connect = screen.getByRole('button', { name: 'Connect key' });
    expect(groupOf(connect)).toEqual([connect, screen.getByRole('button', { name: 'Cancel' })]);
    await user.click(connect);
    expect(connect).toHaveAccessibleName('Connecting…');
    expect(connect).toHaveAttribute('aria-busy', 'true');
    await act(async () => { finish([200, { version: 1, recipients: [] }]); });
    expect(await waitFor(() => screen.getByRole('alert'))).toHaveTextContent('No machine of this plan can take the key yet.');
    expect(connect).toHaveAccessibleName('Connect key');
  });
});
