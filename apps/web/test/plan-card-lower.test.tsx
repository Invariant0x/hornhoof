import { act, fireEvent, render, within } from '@testing-library/react';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Subscriptions } from '../src/screens/Subscriptions';
import type { JobView, PlanFallback, SubView } from '../src/types';
import { ME, mockApi, SUBS } from './api-mock';
import { decl } from './css';
import { waitFor, userEvent, lists, rowOf, openAll, planTab } from './subscriptions-helpers';

vi.mock('../src/ui/AgentTerminal', () => ({
  AgentTerminal: ({ path }: { path: string }) => <div data-testid="live-terminal" data-path={path} />,
}));

/* The Settings tab of a plan's card (#2223, over #1444): the account with its buttons in its title, the fallback plans,
   and what tasks may use, each a block of the card's one pattern. */

afterEach(() => localStorage.clear());

const SHORT = [{ id: 'claude-sonnet-5-5', name: 'Claude Sonnet 5.5' }, { id: 'claude-opus-5-5', name: 'Claude Opus 5.5' }];
const LONG = [
  { id: 'research', name: 'Long-context model for multilingual research with an extended window for whole reports' },
  { id: 'review', name: 'Model for reviewing technical descriptions before they reach a customer' },
];
const NAMED: PlanFallback[] = [{ subscription: 's-codex', model: null }, { subscription: 's-key', model: null }];
const settings = () => planTab(rowOf('Claude'), 'Settings');
const block = (card: HTMLElement, name: string) => within(card).getByRole('region', { name });
const titleButtons = (part: HTMLElement) => [...part.querySelectorAll<HTMLButtonElement>('.cb-head .cb-acts > button')];
const active = () => document.activeElement as HTMLElement | null;

describe("a plan's card, its settings", () => {
  it('stands in three blocks of the Settings tab: the account, the fallback plans and the tasks across the card', async () => {
    lists();
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    expect(within(card).getAllByRole('region').map(region => region.querySelector('h4')?.textContent)).toEqual(['Account', 'Fallback plans', 'Tasks']);
    expect(block(card, 'Tasks')).toHaveClass('wide');
    expect(within(block(card, 'Account')).queryByRole('combobox')).toBeNull();
    /* Tasks may use stands beside its field, as a label of it. */
    expect(within(block(card, 'Tasks')).getByLabelText('Share of Claude for tasks')).toHaveRole('combobox');
    expect(block(card, 'Tasks').querySelector('label')).toHaveTextContent('Tasks may use');
  });

  it('writes each setting as a row of its name and its field, in two halves, Save beside the number', async () => {
    lists();
    render(<Subscriptions me={ME} />);
    await openAll();
    const tasks = block(settings(), 'Tasks');
    expect(tasks.querySelectorAll('.cb-halves > dl.cb-rows')).toHaveLength(2);
    const share = within(tasks).getByRole('combobox', { name: 'Share of Claude for tasks' });
    const limit = within(tasks).getByRole('spinbutton', { name: 'Department turns per machine' });
    const save = within(tasks).getByRole('button', { name: 'Save' });
    const names = [...tasks.querySelectorAll('dt label')];
    expect(names.map(name => name.textContent)).toEqual(['Tasks may use', 'Department turns per machine']);
    expect(names.map(name => name.getAttribute('for'))).toEqual([share.id, limit.id]);
    /* Save is the number's neighbour in one form, and what is wrong comes after both. */
    expect(save.parentElement).toBe(limit.parentElement);
    expect(limit.nextElementSibling).toBe(save);
    expect(decl('.cb-block .plan-limit > .bad', 'flex')).toBe('1 1 100%');
  });

  it("puts Run a test first in the account's title and Remove apart at its end", async () => {
    lists();
    render(<Subscriptions me={ME} />);
    await openAll();
    const account = block(settings(), 'Account');
    const buttons = titleButtons(account);
    expect(buttons.map(b => b.textContent)).toEqual(['Run a test', 'Remove']);
    expect(buttons[0]).toHaveClass('btn');
    expect(buttons.at(-1)).toHaveClass('act', 'danger');
    expect(buttons.at(-1)).toHaveAccessibleName('Remove Claude');
    /* What belongs to a row stands at its end: giving the orchestrator the plan, and signing in with another account. */
    expect(within(account).getByRole('button', { name: 'Use Claude for the orchestrator' })).toHaveClass('cb-end');
  });

  it('gives the filled action to the block above the employees while the plan does not work, and keeps Remove in the account', async () => {
    lists({ 'GET /api/subscriptions': [200, { subscriptions: [{ ...SUBS[0]!, online: false }, ...SUBS.slice(1)] }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = rowOf('Claude');
    const fix = card.querySelector<HTMLElement>('.cb-lead')!;
    expect(within(fix).getAllByRole('button').filter(b => b.classList.contains('btn')).map(b => b.textContent)).toEqual(['Sign in']);
    expect(titleButtons(block(settings(), 'Account')).map(b => b.textContent)).toEqual(['Remove']);
  });

  it('keeps Remove secondary when it is the only action', async () => {
    const theirs = { ...SUBS[0]!, online: false, owner: { id: 'p9', name: 'Olga' }, place: { kind: 'department' as const, id: 'd1', name: 'Sales' } };
    lists({ 'GET /api/subscriptions': [200, { subscriptions: [theirs, ...SUBS.slice(1)] }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    const buttons = titleButtons(block(settings(), 'Account'));
    expect(buttons.map(b => b.textContent)).toEqual(['Remove']);
    expect(buttons[0]).not.toHaveClass('btn');
  });

  it('asks before removing under the rows of the account, and gives the focus back to Remove on cancel', async () => {
    const calls = lists();
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    const account = block(settings(), 'Account');
    await user.click(within(account).getByRole('button', { name: 'Remove Claude' }));
    expect(within(account).getByText('Remove Claude? Its login will be deleted from the machine.')).toBeInTheDocument();
    /* The question takes the focus, on its safe answer. */
    expect(active()).toHaveTextContent('Cancel');
    await user.click(within(account).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(active()).toHaveAccessibleName('Remove Claude'));
    expect(within(account).queryByText(/^Remove Claude\?/)).toBeNull();
    expect(calls.some(c => c.method === 'DELETE')).toBe(false);
  });

  it('keeps the focus on Run a test while the test runs, and does not start a second one', async () => {
    const job: JobView = { id: 'j1', status: 'running', result: null, tail: '', error: null, machine: 'dev-laptop', createdAt: '2026-10-29T10:00:00.000Z', startedAt: '2026-10-29T10:00:00.500Z', finishedAt: null };
    const calls = lists({ 'POST /api/subscriptions/s-claude/test': [201, { job }], 'GET /api/jobs/j1': [200, { job }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    const run = within(settings()).getByRole('button', { name: 'Run a test on Claude' });
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    onTestFinished(() => { vi.useRealTimers(); });
    run.focus();
    await act(async () => { fireEvent.click(run); });
    expect(run).toHaveAttribute('aria-disabled', 'true');
    expect(run).not.toBeDisabled();
    expect(active()).toBe(run);
    await act(async () => { fireEvent.click(run); });
    expect(calls.filter(c => c.path === '/api/subscriptions/s-claude/test')).toHaveLength(1);
    /* What it says while it runs stands in the account's block. */
    expect(block(rowOf('Claude'), 'Account')).toHaveTextContent('Checking. This can take up to two minutes.');
  });
});

describe("a working plan's fallback plans", () => {
  const withNamed = (fallbacks: PlanFallback[], models = SHORT): SubView[] => [{ ...SUBS[0]!, fallbacks }, ...SUBS.slice(1, 3), { ...SUBS[3]!, models }];

  it('numbers each fallback plan and names its model field for the plan', async () => {
    lists({ 'GET /api/subscriptions': [200, { subscriptions: withNamed(NAMED) }] });
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    const entries = [...card.querySelectorAll<HTMLElement>('ol.fallback-list > li.entry')];
    expect(entries.map(e => e.querySelector('.fallback-position')?.textContent)).toEqual(['1', '2']);
    expect(entries.map(e => e.querySelector('.fallback-name')?.textContent)).toEqual(['Codex, Ivan', 'Orchestrator (Anthropic)']);
    /* No word stands beside a field (#2223): its name says whose model it picks. */
    expect(within(entries[0]!).getByRole('combobox', { name: 'Model on Codex, Ivan' })).toBeInTheDocument();
    expect(within(entries[1]!).getByRole('combobox', { name: 'Model on Orchestrator (Anthropic)' })).toHaveValue('');
    /* The value the field shows is the chosen model's whole name, which wraps. */
    expect(entries[1]!.querySelector('.model-value')).toHaveTextContent("The role's model");
    expect(card.querySelector('.plan-fallbacks .cb-note')).toHaveTextContent('At its limit, employees move to the first of these with room.');
  });

  it('says once that any plan of the company with room serves, when none is named', async () => {
    lists();
    render(<Subscriptions me={ME} />);
    await openAll();
    const band = settings().querySelector<HTMLElement>('.plan-fallbacks')!;
    expect([...band.querySelectorAll('.cb-note')].map(p => p.textContent)).toEqual(['Any plan of the company with room for the employee']);
    expect(band.querySelector('ol')).toBeNull();
  });

  it('adds a fallback plan from a list of whole names that opens under Add', async () => {
    const calls = lists({ 'PATCH /api/subscriptions/s-claude': [200, { subscription: { ...SUBS[0]!, fallbacks: [{ subscription: 's-codex', model: null }] } }] });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    const add = within(card).getByRole('button', { name: 'Add a fallback plan for Claude, Ivan' });
    expect(add).toHaveTextContent('Add a fallback plan');
    expect(add).toHaveAttribute('aria-expanded', 'false');
    await user.click(add);
    expect(add).toHaveAttribute('aria-expanded', 'true');
    const choices = within(card).getByRole('list', { name: 'Add a fallback plan for Claude, Ivan' });
    expect(within(choices).getAllByRole('button').map(b => b.textContent)).toEqual(['Codex, Ivan', 'Kimi, Ivan', 'Orchestrator (Anthropic)']);
    await user.keyboard('{Escape}');
    expect(add).toHaveAttribute('aria-expanded', 'false');
    expect(active()).toBe(add);
    await user.click(add);
    await user.click(within(card).getByRole('button', { name: 'Codex, Ivan' }));
    await waitFor(() => expect(calls.find(c => c.method === 'PATCH')).toMatchObject({ path: '/api/subscriptions/s-claude', body: { fallbacks: [{ subscription: 's-codex', model: null }] } }));
    expect(within(card).queryByRole('list', { name: 'Add a fallback plan for Claude, Ivan' })).toBeNull();
  });

  it('chooses a long model from whole names on radio buttons, and returns the focus to the field', async () => {
    const calls = lists({ 'GET /api/subscriptions': [200, { subscriptions: withNamed(NAMED, LONG) }], 'PATCH /api/subscriptions/s-claude': [200, { subscription: { ...SUBS[0]!, fallbacks: NAMED } }] });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    expect(within(card).queryByRole('combobox', { name: 'Model on Orchestrator (Anthropic)' })).toBeNull();
    const field = within(card).getByRole('button', { name: 'Model on Orchestrator (Anthropic)' });
    expect(field).toHaveAttribute('aria-expanded', 'false');
    expect(field).toHaveTextContent("The role's model");
    await user.click(field);
    const group = within(card).getByRole('group', { name: 'Model on Orchestrator (Anthropic)' });
    expect(within(group).getAllByRole('radio').map(r => r.closest('label')!.textContent)).toEqual(["The role's model", LONG[0]!.name, LONG[1]!.name]);
    expect(within(group).getByRole('radio', { name: "The role's model" })).toBeChecked();
    await user.keyboard('{Escape}');
    expect(field).toHaveAttribute('aria-expanded', 'false');
    expect(active()).toBe(field);
    await user.click(field);
    await user.click(within(card).getByRole('radio', { name: LONG[1]!.name }));
    await waitFor(() => expect(calls.find(c => c.method === 'PATCH')?.body).toEqual({ fallbacks: [NAMED[0], { subscription: 's-key', model: 'review' }] }));
    expect(field).toHaveAttribute('aria-expanded', 'false');
    expect(active()).toBe(field);
  });

  it('keeps the focus in a moved fallback plan once the move is saved, on the move that is still possible', async () => {
    const calls = lists({ 'GET /api/subscriptions': [200, { subscriptions: withNamed(NAMED) }], 'PATCH /api/subscriptions/s-claude': [200, { subscription: { ...SUBS[0]!, fallbacks: [NAMED[1]!, NAMED[0]!] } }] });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    await user.click(within(card).getByRole('button', { name: 'Move Codex, Ivan lower' }));
    await waitFor(() => expect([...card.querySelectorAll('.fallback-name')].map(n => n.textContent)).toEqual(['Orchestrator (Anthropic)', 'Codex, Ivan']));
    expect(calls.filter(c => c.method === 'PATCH')).toHaveLength(1);
    /* Last now, it cannot go lower: the focus stays in it, on Higher. */
    await waitFor(() => expect(active()).toHaveAccessibleName('Move Codex, Ivan higher'));
    expect(card.querySelector('.plan-fallbacks [role="status"]')).toHaveTextContent('Codex, Ivan is now number 2 of the fallback plans.');
  });

  it('moves the focus to the next fallback plan once one is removed, and to Add when none is left', async () => {
    const one = [NAMED[0]!];
    let saved: PlanFallback[] = NAMED;
    mockApi({
      'GET /api/nodes/commands': [200, { commands: [] }],
      'GET /api/subscriptions': [200, { subscriptions: withNamed(NAMED) }],
      'PATCH /api/subscriptions/s-claude': (body: unknown) => {
        saved = (body as { fallbacks: PlanFallback[] }).fallbacks;
        return [200, { subscription: { ...SUBS[0]!, fallbacks: saved } }];
      },
    });
    const user = userEvent.setup();
    render(<Subscriptions me={ME} />);
    await openAll();
    const card = settings();
    await user.click(within(card).getByRole('button', { name: 'Remove Orchestrator (Anthropic) from the fallback plans' }));
    await waitFor(() => expect(saved).toEqual(one));
    await waitFor(() => expect(active()).toHaveAccessibleName('Model on Codex, Ivan'));
    await user.click(within(card).getByRole('button', { name: 'Remove Codex, Ivan from the fallback plans' }));
    await waitFor(() => expect(saved).toEqual([]));
    await waitFor(() => expect(active()).toHaveAccessibleName('Add a fallback plan for Claude, Ivan'));
  });

  it('names the model field and the move in Russian', async () => {
    localStorage.setItem('hh-lang', 'ru');
    lists({ 'GET /api/subscriptions': [200, { subscriptions: withNamed(NAMED) }] });
    render(<LanguageProvider><Subscriptions me={ME} /></LanguageProvider>);
    await openAll();
    const card = planTab(rowOf('Claude'), 'Настройки');
    expect(within(card).getAllByRole('combobox', { name: /^Модель на / })).toHaveLength(2);
    expect(within(card).getByRole('button', { name: 'Добавить запасной тариф для Claude, Ivan' })).toHaveAttribute('aria-expanded', 'false');
  });
});
