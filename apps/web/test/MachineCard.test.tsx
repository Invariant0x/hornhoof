import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Machines } from '../src/screens/Machines';
import type { ConnectionHistory, MachineView } from '../src/types';
import { accessView, MACHINES, ME, mockApi, SUBS } from './api-mock';
import { decl } from './css';
import { shownTable } from './shown-table';

/* The lower part of a machine's card (#1027), now in its Settings tab (#2190): three blocks of their own with a heading
   each, what the machine is for the company's server, what it is and who may reach it, and what its owner sets; the
   connection to the server in a tab of its own. */

const held = (over: object) => ({ number: null, why: null, pin: null, unfit: null, copy: null, leftAt: null, ...over });
/* dev-laptop of the CEO: second in line with an up-to-date copy, its programs, open to the orchestrator, keeping backups,
   and joined before machines had a core. */
const LAPTOP: MachineView = {
  ...MACHINES[0]!,
  data: held({ number: 2, why: 'always.best_link', copy: { line: 'ready' } }),
  programs: [{ id: 'claude', version: '2.1.0', updating: false, failed: false }],
  access: accessView('dev-laptop', { machine: { id: 'm1' } }),
  keepsBackups: true,
  heldBackups: 2,
  needsCore: true,
} as MachineView;
const QUIET: ConnectionHistory = { summary: { drops: 0, averageMs: null, cause: null }, events: [] };

const LOWER = {
  en: ['Server and data copy', 'System and programs', 'Settings and actions', 'Connection to the server'],
  ru: ['Сервер и копия данных', 'Система и программы', 'Настройки и действия', 'Связь с сервером'],
};

function show(language: 'en' | 'ru' = 'en', machine: MachineView = LAPTOP, more: Parameters<typeof mockApi>[0] = {}) {
  localStorage.setItem('hh-lang', language);
  const calls = mockApi({
    'GET /api/subscriptions': [200, { subscriptions: SUBS }],
    'GET /api/machines': [200, { machines: [machine], builtin: null, priority: true }],
    'GET /api/machines/m1/connections': [200, QUIET],
    ...more,
  });
  render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
  return calls;
}

async function open(name = 'dev-laptop') {
  await shownTable();
  fireEvent.click(screen.getByRole('button', { name: new RegExp(`^(Open the card of |Открыть карточку )${name}$`) }));
  return screen.getByRole('article', { name });
}

/* Opens a tab of the card by its name, a tab with a mark too, and gives the card back. */
const inTab = (card: HTMLElement, name: string) => {
  fireEvent.click(within(card).getByRole('tab', { name: new RegExp(`^${name}(, |$)`) }));
  return card;
};
const SETTINGS = { en: 'Settings', ru: 'Настройки' };
const settings = async (language: 'en' | 'ru' = 'en', name?: string) => inTab(await open(name), SETTINGS[language]);
const block = (card: HTMLElement, name: string) => within(card).getByRole('region', { name });

afterEach(() => localStorage.clear());

describe("the lower part of a machine's card", () => {
  it.each(['en', 'ru'] as const)('stands in three blocks of its own in the Settings tab, each with its heading, and the connection in a tab of its own, in %s', async language => {
    show(language);
    const card = await settings(language);
    const names = () => within(card).getAllByRole('region').map(region => region.getAttribute('aria-label') ?? region.querySelector('h4')?.textContent);
    expect(names().filter(name => LOWER[language].includes(name ?? ''))).toEqual(LOWER[language].slice(0, 3));
    inTab(card, language === 'en' ? 'Connection' : 'Связь');
    await within(card).findByText(language === 'en' ? 'Stable' : 'Стабильна');
    expect(names().filter(name => LOWER[language].includes(name ?? ''))).toEqual(LOWER[language].slice(3));
  });

  it('opens on the Resources tab, with the resources and the disk, and keeps the plans and adding one in the Plans tab', async () => {
    show();
    const card = await open();
    expect(within(card).getByRole('tab', { name: 'Resources' })).toHaveAttribute('aria-selected', 'true');
    const resources = within(card).getByRole('tabpanel');
    expect(within(resources).getAllByRole('heading').map(heading => heading.textContent)).toEqual(['Resources']);
    expect(resources.querySelectorAll('.gauge')).toHaveLength(4);
    const plans = within(inTab(card, 'Plans')).getByRole('tabpanel');
    expect(within(plans).getByRole('list', { name: 'Plans on this machine' })).toBeInTheDocument();
    expect(within(plans).queryByRole('checkbox')).toBeNull();
    expect(within(plans).getAllByRole('button').map(button => button.textContent)).toEqual(['Add my plan']);
  });

  it("puts the server's order, the choice of the place and the copy in the first block", async () => {
    show();
    const role = block(await settings(), 'Server and data copy');
    expect(within(role).getByRole('heading', { name: 'Priority' })).toBeInTheDocument();
    expect(within(role).getByRole('radiogroup', { name: 'Priority' })).toBeInTheDocument();
    expect(within(role).getByText('2')).toBeInTheDocument();
    const copy = within(role).getByRole('heading', { name: 'Data copy' }).closest('section')!;
    expect(copy).toHaveTextContent('Copy: up to date');
  });

  it('puts the owner, the system and the programs in the second block, and the access at the top of the card', async () => {
    show();
    const system = block(await settings(), 'System and programs');
    const fact = (label: string) => within(system).getByText(label, { selector: 'dt' }).nextElementSibling?.textContent;
    expect(fact('Owner')).toBe('Ivan');
    expect(fact('System')).toBe('macOS, arm64');
    expect(within(system).getByRole('heading', { name: 'Agent programs' })).toBeInTheDocument();
    expect(fact('Claude Code')).toBe('2.1.0');
    expect(within(system).getByRole('button', { name: 'Update programs' })).toBeInTheDocument();
    expect(within(system).queryByRole('region', { name: 'Computer access' })).toBeNull();
    const access = screen.getByRole('region', { name: 'Computer access' });
    expect(access.closest('.mc-now')).not.toBeNull();
    expect(within(access).getByText('Access open')).toBeInTheDocument();
    expect(within(access).getByText('For the orchestrator')).toBeInTheDocument();
    expect(within(access).getByRole('button', { name: 'Close access' })).toBeInTheDocument();
  });

  it("keeps every setting and action of the owner in the third block, the question before Disconnect too", async () => {
    show();
    const owner = block(await settings(), 'Settings and actions');
    expect(within(owner).getByRole('checkbox', { name: "Lend dev-laptop to the company's test runs" })).toBeChecked();
    expect(within(owner).getByRole('checkbox', { name: "Keep the company's backups on dev-laptop" })).toBeChecked();
    expect(within(owner).getByText('Backups held: 2')).toBeInTheDocument();
    const actions = within(owner).getAllByRole('button').map(button => button.textContent);
    expect(actions).toEqual(['Make dev-laptop a full machine of the company', 'Disconnect']);
    await userEvent.setup().click(within(owner).getByRole('button', { name: 'Disconnect dev-laptop' }));
    expect(within(owner).getByText(/^Disconnect dev-laptop\?/)).toBeInTheDocument();
    expect(within(owner).getByRole('button', { name: 'Yes, disconnect' })).toBeInTheDocument();
  });

  it("puts the owner's buttons in one group under the settings: the main one first, Disconnect last (#1036)", async () => {
    show();
    const owner = block(await settings(), 'Settings and actions');
    const facts = owner.querySelector('dl.facts')!;
    const groups = owner.querySelectorAll('.entry-actions');
    expect(groups).toHaveLength(1);
    const group = groups[0]!;
    expect(facts.compareDocumentPosition(group) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect([...group.children].map(button => button.textContent)).toEqual(['Make dev-laptop a full machine of the company', 'Disconnect']);
    expect(group.lastElementChild).toHaveClass('danger');
  });

  it.each(['add', 'core'] as const)('gives Cancel under the %s command a group of its own on the end edge, a button of 44 px', async kind => {
    const command = { id: 'c1', kind, plans: [], machineId: 'm1', machine: 'dev-laptop', command: 'curl -fsSL https://hq.acme.com/install.sh | bash', expiresAt: new Date(Date.now() + 86_400_000).toISOString() };
    show('en', LAPTOP, { 'GET /api/nodes/commands': [200, { commands: [command] }] });
    /* A machine with a command still open stands open by itself, the command under the card whatever its tab. */
    const card = await screen.findByRole('article', { name: 'dev-laptop' });
    const cancel = await within(card).findByRole('button', { name: 'Cancel' });
    expect(cancel.closest('.add-plan')).not.toBeNull();
    expect(cancel.closest('[role="tabpanel"]')).toBeNull();
    expect(cancel.parentElement).toHaveClass('entry-actions');
    expect(cancel).toHaveClass('btn', 'ghost');
    expect(cancel).not.toHaveClass('small');
  });

  it('writes the blocks in plain lines, with no note striped at its side, and gives their buttons a group of their own', async () => {
    show();
    const card = await settings();
    for (const name of LOWER.en.slice(0, 3)) {
      const region = block(card, name);
      expect(region.querySelector('.machine-note'), name).toBeNull();
      for (const button of within(region).queryAllByRole('button')) expect(button.parentElement?.classList.contains('entry-actions'), `${name}: ${button.textContent}`).toBe(true);
    }
  });

  it('gives the choices and switches of the blocks 44 px, and lays the blocks out by the width of the card', () => {
    expect(decl('.mc-blk .pm-opt', 'min-block-size')).toBe('44px');
    expect(decl('.mc-blk .lend', 'min-block-size')).toBe('44px');
    expect(decl('.mc-blk .pmode select', 'block-size')).toBe('44px');
    expect(decl('.mc-blocks', 'grid-column')).toBe('1 / -1');
    expect(decl('.mc-blocks', 'grid-template-columns', 'card (min-width: 700px)')).toBe('repeat(2, minmax(0, 1fr))');
    expect(decl('.mc-blocks', 'grid-template-columns', 'card (min-width: 1180px)')).toBe('repeat(3, minmax(0, 1fr))');
  });

  it('says nothing of the server where the machine has no part in it, and keeps the other two blocks', async () => {
    show('en', { ...MACHINES[1]!, owner: { id: 'p1', name: 'Ivan' }, online: true } as MachineView);
    const card = inTab(await open('build-box'), 'Settings');
    expect(within(card).queryByRole('region', { name: 'Server and data copy' })).toBeNull();
    expect(block(card, 'System and programs')).toBeInTheDocument();
    expect(block(card, 'Settings and actions')).toBeInTheDocument();
  });
});

describe("the tabs of a machine's card (#2190)", () => {
  it('keeps the load on top, switches tabs by the arrow keys, keeps the chosen tab through a refresh and marks the tab of a problem', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const calls = show('en', { ...LAPTOP, lendsTests: false } as MachineView);
    const card = await open();
    /* The load stands above the tabs: a short line of what the machine has, then what runs there. */
    const tablist = within(card).getByRole('tablist', { name: 'More about dev-laptop' });
    const short = card.querySelector('.mc-short')!;
    expect([...short.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual(['Load', 'Memory', 'Disk']);
    expect([...short.querySelectorAll('dd')].map(dd => dd.textContent)).toEqual(['25% of 8 cores', '6 of 12 GB free', '120 of 460 GB free']);
    const running = within(card).getByRole('region', { name: 'What runs on dev-laptop now' });
    for (const top of [short, running]) expect(top.compareDocumentPosition(tablist) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(tablist.contains(running)).toBe(false);
    /* The problem the top shows as a badge marks the tab that says it in words. */
    expect(within(card).getByText('Off checks', { selector: '.badge' })).toBeInTheDocument();
    const tabs = within(tablist).getAllByRole('tab');
    expect(tabs.map(tab => [tab.textContent, tab.getAttribute('aria-label'), Boolean(tab.querySelector('.tab-mark'))])).toEqual([
      ['Resources', null, false], ['Plans', null, false], ['Settings', 'Settings, needs attention', true], ['Connection', null, false],
    ]);
    const panel = within(card).getByRole('tabpanel');
    expect(tabs.map(tab => tab.getAttribute('aria-controls'))).toEqual(tabs.map(() => panel.id));
    expect(tabs.map(tab => tab.getAttribute('aria-selected'))).toEqual(['true', 'false', 'false', 'false']);
    expect(tabs.map(tab => tab.tabIndex)).toEqual([0, -1, -1, -1]);
    /* The arrow keys go round the tabs, and the focus goes with them. */
    tabs[0]!.focus();
    fireEvent.keyDown(tabs[0]!, { key: 'ArrowLeft' });
    expect(tabs[3]).toHaveAttribute('aria-selected', 'true');
    expect(tabs[3]).toHaveFocus();
    fireEvent.keyDown(tabs[3]!, { key: 'ArrowRight' });
    fireEvent.keyDown(tabs[0]!, { key: 'ArrowRight' });
    expect(tabs[1]).toHaveFocus();
    expect(within(card).getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[1]!.id);
    expect(within(card).getByRole('list', { name: 'Plans on this machine' })).toBeInTheDocument();
    fireEvent.keyDown(tabs[1]!, { key: 'ArrowRight' });
    expect(tabs[2]).toHaveAttribute('aria-selected', 'true');
    expect(tabs.map(tab => tab.tabIndex)).toEqual([-1, -1, 0, -1]);
    expect(within(card).getByText('Taken off checks: none of its nodes, the built-in one too, takes parts of test runs or work runs.', { selector: 'p' })).toBeInTheDocument();
    /* The list looks again every few seconds; the card keeps its tab. */
    const loads = () => calls.filter(c => c.method === 'GET' && c.path === '/api/machines').length;
    const before = loads();
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(loads()).toBeGreaterThan(before);
    expect(within(card).getByRole('tab', { name: 'Settings, needs attention' })).toHaveAttribute('aria-selected', 'true');
    expect(block(card, 'Settings and actions')).toBeInTheDocument();
  });

  it('lets the names of its tabs wrap, a touch high, with no cut', () => {
    expect(decl('.card-tablist', 'flex-wrap')).toBe('wrap');
    expect(decl('.card-tablist > [role="tab"]', 'min-block-size')).toBe('44px');
    expect(decl('.card-tablist > [role="tab"]', 'white-space')).toBe('normal');
    expect(decl('.card-tablist > [role="tab"]', 'text-overflow')).toBeUndefined();
  });
});

/* #2309: a machine runs no more turns at once than its ceiling, over all its plans and departments; its card says how
   many run and the ceiling, and nothing of them for a machine whose node said nothing of its processors. */
describe("a machine's turns at its ceiling", () => {
  it.each([
    ['en', ['Load', 'Memory', 'Disk', 'Turns'], "3 of 9, the machine's ceiling"],
    ['ru', ['Загрузка', 'Память', 'Диск', 'Ходы'], '3 из 9, потолок машины'],
  ] as const)('says how many turns run and its ceiling in the line on top, in %s', async (language, labels, turns) => {
    show(language, { ...LAPTOP, turns: { running: 3, ceiling: 9 } } as MachineView);
    const short = (await open()).querySelector('.mc-short')!;
    expect([...short.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual(labels);
    expect(short.querySelectorAll('dd')[3]?.textContent).toBe(turns);
  });
});

describe("a machine whose system killed a program for want of memory", () => {
  const SHORT = {
    en: 'The machine reported a shortage of memory. New agent programs wait, and what already runs there goes on.',
    ru: 'Машина сообщила о нехватке памяти. Новые программы агентов ждут, а то, что там уже работает, продолжается.',
  };

  it.each(['en', 'ru'] as const)('says so under its resources in one plain line with no figures, in %s', async language => {
    show(language, { ...LAPTOP, load: { ...LAPTOP.load!, memoryShort: true } } as MachineView);
    const card = await open();
    const line = await within(card).findByText(SHORT[language]);
    expect(line).toHaveClass('machine-note');
    expect(line.textContent).not.toMatch(/\d/);
  });

  it('says nothing of it once a report finds no new kill', async () => {
    show('en', { ...LAPTOP, load: { ...LAPTOP.load!, memoryShort: false } } as MachineView);
    const card = await open();
    expect(card.querySelectorAll('.gauge')).toHaveLength(4);
    expect(within(card).queryByText(SHORT.en)).toBeNull();
  });
});
