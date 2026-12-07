import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Machines } from '../src/screens/Machines';
import type { ConnectionHistory, MachineView } from '../src/types';
import { accessView, MACHINES, ME, mockApi, SUBS } from './api-mock';
import { decl } from './css';
import { shownTable } from './shown-table';

/* A machine's card (#2223): its head, its tabs right under it, and in the open tab the blocks of one pattern, each with
   its title and buttons in one row over its rows. */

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

const SETTINGS_BLOCKS = {
  en: ['Machine', 'Computer access', 'Agent programs', 'Company use', 'Server and data copy'],
  ru: ['Машина', 'Доступ к машине', 'Программы агентов', 'Для компании', 'Сервер и копия данных'],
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

/* Opens a tab of the card by its name, with its count or its mark too, and gives the card back. */
const inTab = (card: HTMLElement, name: string) => {
  fireEvent.click(within(card).getByRole('tab', { name: new RegExp(`^${name}( \\d+)?(, |$)`) }));
  return card;
};
const SETTINGS = { en: 'Settings', ru: 'Настройки' };
const settings = async (language: 'en' | 'ru' = 'en', name?: string) => inTab(await open(name), SETTINGS[language]);
const block = (card: HTMLElement, name: string) => within(card).getByRole('region', { name });
const blockNames = (card: HTMLElement) => within(card).queryAllByRole('region').map(region => region.querySelector('h4')?.textContent);
const fact = (region: HTMLElement, label: string) => within(region).getByText(label, { selector: 'dt' }).nextElementSibling?.textContent;
const titleButtons = (region: HTMLElement) => [...region.querySelectorAll('.cb-head .cb-acts > button')];

afterEach(() => localStorage.clear());

describe("the blocks of a machine's card", () => {
  it.each(['en', 'ru'] as const)('stand in the Settings tab, each named by its title, and the connection in a tab of its own, in %s', async language => {
    show(language);
    const card = await settings(language);
    expect(blockNames(card)).toEqual(SETTINGS_BLOCKS[language]);
    inTab(card, language === 'en' ? 'Connection' : 'Связь');
    await within(card).findByText(language === 'en' ? 'Stable' : 'Стабильна');
    expect(blockNames(card)).toHaveLength(1);
    expect(blockNames(card)[0]).toBe(language === 'en' ? 'Connection' : 'Связь');
  });

  it('opens on the employees, with the resources in the next tab and the plans and adding one in the Plans tab', async () => {
    show();
    const card = await open();
    expect(within(card).getByRole('tab', { name: 'Employees 2' })).toHaveAttribute('aria-selected', 'true');
    expect(within(within(card).getByRole('tabpanel')).getByRole('list', { name: 'Development' })).toBeInTheDocument();
    const now = block(inTab(card, 'Resources'), 'Now');
    expect([...now.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual(['Load', 'Memory', 'Disk', 'Processor']);
    expect(fact(now, 'Load')).toBe('25% of 8 cores');
    expect(fact(now, 'Disk')).toBe('120 of 460 GB free');
    expect(now.querySelectorAll('.cb-bar')).toHaveLength(3);
    const plans = block(inTab(card, 'Plans'), 'Plans on this machine');
    expect(plans.querySelectorAll('dt')).toHaveLength(2);
    expect(within(plans).queryByRole('checkbox')).toBeNull();
    expect(titleButtons(plans).map(button => button.textContent)).toEqual(['Add my plan']);
  });

  it("puts the server's order, the choice of the place and the copy in one block across the card", async () => {
    show();
    const server = block(await settings(), 'Server and data copy');
    expect(server).toHaveClass('wide');
    expect([...server.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual(['Priority', 'Data copy', 'Server order']);
    expect(within(server).getByRole('radiogroup', { name: 'Server order' })).toBeInTheDocument();
    expect(fact(server, 'Priority')).toContain('2');
    expect(fact(server, 'Data copy')).toBe('Up to date');
  });

  it('puts the owner and the system in the Machine block, and the access and the programs in blocks of their own', async () => {
    show();
    const card = await settings();
    const machine = block(card, 'Machine');
    expect(fact(machine, 'Owner')).toBe('Ivan');
    expect(fact(machine, 'System')).toBe('macOS, arm64');
    const access = block(card, 'Computer access');
    expect(fact(access, 'State')).toBe('Open');
    expect(fact(access, 'Open to')).toBe('The orchestrator');
    expect(titleButtons(access).map(button => button.textContent)).toEqual(['Close access']);
    const programs = block(card, 'Agent programs');
    expect(fact(programs, 'Claude Code')).toBe('2.1.0');
    expect(titleButtons(programs).map(button => button.textContent)).toEqual(['Update programs']);
  });

  it("keeps the owner's switches in Company use, and asks before Disconnect in the Machine block", async () => {
    show();
    const card = await settings();
    const use = block(card, 'Company use');
    expect([...use.querySelectorAll('dt')].map(name => name.textContent)).toEqual(['Test runs', 'Backups']);
    expect(within(use).getByRole('checkbox', { name: "Lend dev-laptop to the company's test runs" })).toBeChecked();
    expect(within(use).getByRole('checkbox', { name: "Keep the company's backups on dev-laptop" })).toBeChecked();
    expect(within(use).getByText('2 held')).toBeInTheDocument();
    const machine = block(card, 'Machine');
    await userEvent.setup().click(within(machine).getByRole('button', { name: 'Disconnect dev-laptop' }));
    expect(within(machine).getByText(/^Disconnect dev-laptop\?/)).toBeInTheDocument();
    expect(within(machine).getByRole('button', { name: 'Yes, disconnect' })).toBeInTheDocument();
  });

  it("puts the owner's buttons in the title row of the Machine block: the main one first, Disconnect last (#1036)", async () => {
    show();
    const buttons = titleButtons(block(await settings(), 'Machine'));
    expect(buttons.map(button => button.textContent)).toEqual(['Make dev-laptop a full machine of the company', 'Disconnect']);
    expect(buttons.at(-1)).toHaveClass('danger');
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

  it('writes the blocks in plain rows, their buttons in their title row or a group of their own', async () => {
    show();
    const card = await settings();
    for (const name of SETTINGS_BLOCKS.en) {
      for (const button of within(block(card, name)).queryAllByRole('button')) expect(button.parentElement?.matches('.cb-acts, .entry-actions'), `${name}: ${button.textContent}`).toBe(true);
    }
  });

  it('gives the controls 32 px with a mouse and 44 px to a finger, and lays the blocks out by the width of the panel', () => {
    expect(decl('.cb-block', '--cb-control')).toBe('32px');
    expect(decl('.cb-block', '--cb-control', '(max-width: 760px), (pointer: coarse)')).toBe('44px');
    expect(decl('.cb-block .plan-limit > input', 'block-size')).toBe('44px');
    expect(decl('.cb-select > select', 'block-size')).toBe('44px');
    expect(decl('.cb-rows', 'grid-template-columns')).toBe('224px minmax(0, 1fr)');
    expect(decl('.cb-blocks', 'grid-template-columns')).toBe('minmax(0, 1fr)');
    expect(decl('.cb-blocks', 'grid-template-columns', 'panel (min-width: 1240px)')).toBe('repeat(2, minmax(0, 1fr))');
    expect(decl('.cb-rows', 'grid-template-columns', 'block (max-width: 459px)')).toBe('minmax(0, 1fr)');
  });

  it('says nothing of the server where the machine has no part in it, and keeps the other blocks', async () => {
    show('en', { ...MACHINES[1]!, owner: { id: 'p1', name: 'Ivan' }, online: true } as MachineView);
    const card = inTab(await open('build-box'), 'Settings');
    expect(blockNames(card)).toEqual(expect.arrayContaining(['Machine', 'Agent programs', 'Company use']));
    expect(blockNames(card)).not.toContain('Server and data copy');
  });
});

describe("the tabs of a machine's card (#2190)", () => {
  it('stand right under the head, are chosen by the arrow keys, keep the chosen one through a refresh and mark a problem', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const calls = show('en', { ...LAPTOP, lendsTests: false } as MachineView);
    const card = await open();
    const tablist = within(card).getByRole('tablist', { name: 'More about dev-laptop' });
    const head = card.querySelector('.cv-head')!;
    expect(head.compareDocumentPosition(tablist) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(head.nextElementSibling).toBe(tablist.parentElement);
    /* The problem the head shows as a badge marks the tab that says it in words. */
    expect(within(card).getByText('Off checks', { selector: '.badge' })).toBeInTheDocument();
    const tabs = within(tablist).getAllByRole('tab');
    expect(tabs.map(tab => [tab.textContent, tab.getAttribute('aria-label'), Boolean(tab.querySelector('.tab-mark'))])).toEqual([
      ['Employees 2', null, false], ['Resources', null, false], ['Plans', null, false], ['Settings', 'Settings, needs attention', true], ['Connection', null, false],
    ]);
    const panel = within(card).getByRole('tabpanel');
    expect(tabs.map(tab => tab.getAttribute('aria-controls'))).toEqual(tabs.map(() => panel.id));
    expect(tabs.map(tab => tab.getAttribute('aria-selected'))).toEqual(['true', 'false', 'false', 'false', 'false']);
    expect(tabs.map(tab => tab.tabIndex)).toEqual([0, -1, -1, -1, -1]);
    /* The arrow keys go round the tabs, and the focus goes with them. */
    tabs[0]!.focus();
    fireEvent.keyDown(tabs[0]!, { key: 'ArrowLeft' });
    expect(tabs[4]).toHaveAttribute('aria-selected', 'true');
    expect(tabs[4]).toHaveFocus();
    fireEvent.keyDown(tabs[4]!, { key: 'ArrowRight' });
    fireEvent.keyDown(tabs[0]!, { key: 'End' });
    expect(tabs[4]).toHaveFocus();
    fireEvent.keyDown(tabs[4]!, { key: 'Home' });
    fireEvent.keyDown(tabs[0]!, { key: 'ArrowRight' });
    fireEvent.keyDown(tabs[1]!, { key: 'ArrowRight' });
    expect(tabs[2]).toHaveFocus();
    expect(within(card).getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[2]!.id);
    expect(block(card, 'Plans on this machine')).toBeInTheDocument();
    fireEvent.keyDown(tabs[2]!, { key: 'ArrowRight' });
    expect(tabs[3]).toHaveAttribute('aria-selected', 'true');
    expect(tabs.map(tab => tab.tabIndex)).toEqual([-1, -1, -1, 0, -1]);
    expect(within(block(card, 'Company use')).getByRole('status')).toHaveTextContent('Taken off checks: none of its nodes, the built-in one too, takes parts of test runs or work runs.');
    /* The list looks again every few seconds; the card keeps its tab. */
    const loads = () => calls.filter(c => c.method === 'GET' && c.path === '/api/machines').length;
    const before = loads();
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(loads()).toBeGreaterThan(before);
    expect(within(card).getByRole('tab', { name: 'Settings, needs attention' })).toHaveAttribute('aria-selected', 'true');
    expect(block(card, 'Company use')).toBeInTheDocument();
  });

  it('mirrors the arrows of the tabs where the page runs right to left, and leaves every other key alone', async () => {
    document.documentElement.dir = 'rtl';
    onTestFinished(() => { document.documentElement.removeAttribute('dir'); });
    show();
    const card = await open();
    const tabs = within(card).getAllByRole('tab');
    tabs[0]!.focus();
    expect(fireEvent.keyDown(tabs[0]!, { key: 'ArrowLeft' })).toBe(false);
    expect(tabs[1]).toHaveFocus();
    fireEvent.keyDown(tabs[1]!, { key: 'ArrowRight' });
    expect(tabs[0]).toHaveFocus();
    expect(fireEvent.keyDown(tabs[0]!, { key: 'ArrowDown' })).toBe(true);
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true');
  });

  /* The server still names those placed on an offline machine: the tab shows them with Open, as the card did before its
     tabs, and says the machine is offline only when nobody is there. */
  it('count no employees and mark the connection while the machine is offline, and still show who is placed there', async () => {
    show('en', { ...LAPTOP, online: false, load: null } as MachineView);
    const card = await open();
    const tabs = within(card).getAllByRole('tab');
    expect(tabs.map(tab => tab.textContent)).toEqual(['Employees', 'Resources', 'Plans', 'Settings', 'Connection']);
    expect(within(card).getByRole('tab', { name: 'Connection, needs attention' })).toBeInTheDocument();
    const panel = within(card).getByRole('tabpanel');
    expect(within(panel).getByRole('button', { name: 'Open Bruno' })).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: 'Open Vera' })).toBeInTheDocument();
    expect(panel).not.toHaveTextContent('Nothing, the machine is offline.');
  });

  it('says the machine is offline in its Employees tab while nobody is placed there', async () => {
    show('en', { ...LAPTOP, online: false, load: null, running: { agents: [], parts: [] } } as MachineView);
    const card = await open();
    expect(within(card).getByRole('tabpanel')).toHaveTextContent('Nothing, the machine is offline.');
  });

  it('are plates that wrap, a touch high, with no cut of their words', () => {
    expect(decl('.card-tablist', 'flex-wrap')).toBe('wrap');
    expect(decl('.card-tablist > [role="tab"]', 'min-block-size')).toBe('44px');
    expect(decl('.card-tablist > [role="tab"]', 'min-inline-size')).toBe('44px');
    expect(decl('.card-tablist > [role="tab"]', 'text-overflow')).toBeUndefined();
    expect(decl('.card-tablist > [role="tab"][aria-selected="true"]', 'background')).toBe('var(--btn)');
    expect(decl('.card-tablist > [role="tab"]', 'flex', '(max-width: 760px)')).toBe('1 1 auto');
  });
});

describe('a button that waits for a machine that is not connected', () => {
  it('says beside the plans to choose from that the plan waits for the machine', async () => {
    show('en', { ...LAPTOP, online: false, load: null, plans: [] } as MachineView);
    const card = inTab(await open(), 'Plans');
    await userEvent.setup().click(within(card).getByRole('button', { name: 'Add my plan to dev-laptop' }));
    expect(within(block(card, 'Plans on this machine')).getByRole('status')).toHaveTextContent('The plan is added once the command has run on this machine and the machine is connected.');
  });

  it('says in the Server block that the move runs once the machine is connected, as soon as it is asked', async () => {
    show('en', { ...LAPTOP, online: false, load: null } as MachineView, { 'GET /api/machines': [200, { machines: [{ ...LAPTOP, online: false, load: null }], builtin: null, priority: true, canMove: true }] });
    const server = block(await settings(), 'Server and data copy');
    expect(within(server).queryByText('Runs once this machine is connected. The request waits for a day.')).toBeNull();
    await userEvent.setup().click(within(server).getByRole('button', { name: 'Move the server here' }));
    expect(within(server).getByText('Runs once this machine is connected. The request waits for a day.')).toHaveAttribute('role', 'status');
  });
});

/* #2309: a machine runs no more turns at once than its ceiling, over all its plans and departments; its card says how
   many run and the ceiling under its resources now, and nothing of them for a machine whose node said nothing of its
   processors. */
describe("a machine's turns at its ceiling", () => {
  it.each([
    ['en', 'Resources', 'Now', ['Load', 'Memory', 'Disk', 'Processor', 'Turns'], "3 of 9, the machine's ceiling"],
    ['ru', 'Ресурсы', 'Сейчас', ['Загрузка', 'Память', 'Диск', 'Процессор', 'Ходы'], '3 из 9, потолок машины'],
  ] as const)('says how many turns run and its ceiling among what it reads now, in %s', async (language, tab, title, labels, turns) => {
    show(language, {
      ...LAPTOP,
      load: { ...LAPTOP.load!, ioPressure: { state: 'unavailable' }, diskTemp: { state: 'unavailable' } },
      turns: { running: 3, ceiling: 9 },
    } as MachineView);
    const now = block(inTab(await open(), tab), title);
    expect([...now.querySelectorAll('dt')].map(dt => dt.textContent)).toEqual(labels);
    expect(fact(now, labels[4])).toBe(turns);
  });

  it.each([
    [
      'en',
      'Resources',
      'Now',
      'Turns',
      { baseCeiling: 9, since: '2026-11-20T12:00:00.000Z', ioFullPct: null, ioSomePct: null, tempCelsius: 81.4, tempLimitCelsius: 83.5 },
      '2 of 3, lowered from 9 (hot disk, 81.4 °C at 83.5 °C limit)',
      'The machine lowered its turn ceiling while its disk is busy or hot. Running turns go on, and new turns wait in line.',
    ],
    [
      'ru',
      'Ресурсы',
      'Сейчас',
      'Ходы',
      { baseCeiling: 9, since: '2026-11-20T12:00:00.000Z', ioFullPct: null, ioSomePct: null, tempCelsius: 81.4, tempLimitCelsius: 83.5 },
      '2 из 3, снижен с 9 (диск горячий, 81,4 °C при пороге 83,5 °C)',
      'Машина снизила потолок ходов из-за нагрузки или нагрева диска. Идущие ходы продолжаются, новые ждут очереди.',
    ],
    [
      'ru',
      'Ресурсы',
      'Сейчас',
      'Ходы',
      { baseCeiling: 26, since: '2026-11-20T12:00:00.000Z', ioFullPct: 54, ioSomePct: 68, tempCelsius: 81.4, tempLimitCelsius: 83.5 },
      '2 из 1, снижен с 26 (давление IO 54%; диск горячий, 81,4 °C при пороге 83,5 °C)',
      'Машина снизила потолок ходов из-за нагрузки или нагрева диска. Идущие ходы продолжаются, новые ждут очереди.',
    ],
    [
      'en',
      'Resources',
      'Now',
      'Turns',
      { baseCeiling: 26, since: '2026-11-20T12:00:00.000Z', ioFullPct: 54, ioSomePct: 68, tempCelsius: null, tempLimitCelsius: null },
      '2 of 1, lowered from 26 (disk IO wait 54%)',
      'The machine lowered its turn ceiling while its disk is busy or hot. Running turns go on, and new turns wait in line.',
    ],
    [
      'en',
      'Resources',
      'Now',
      'Turns',
      { baseCeiling: 9, since: '2026-11-20T12:00:00.000Z', ioFullPct: 10, ioSomePct: 65, tempCelsius: null, tempLimitCelsius: null },
      '2 of 1, lowered from 9 (partial disk IO wait 65%)',
      'The machine lowered its turn ceiling while its disk is busy or hot. Running turns go on, and new turns wait in line.',
    ],
    [
      'ru',
      'Ресурсы',
      'Сейчас',
      'Ходы',
      { baseCeiling: 9, since: '2026-11-20T12:00:00.000Z', ioFullPct: 10, ioSomePct: 65, tempCelsius: null, tempLimitCelsius: null },
      '2 из 1, снижен с 9 (частичное давление IO 65%)',
      'Машина снизила потолок ходов из-за нагрузки или нагрева диска. Идущие ходы продолжаются, новые ждут очереди.',
    ],
  ] as const)('shows a lowered ceiling with its IO or temperature reason and warning in %s', async (language, tab, title, label, throttle, expected, note) => {
    const ceiling = throttle.ioFullPct !== null ? 1 : 3;
    show(language, { ...LAPTOP, turns: { running: 2, ceiling, throttle } } as MachineView);
    const card = await open();
    const resTab = within(card).getByRole('tab', { name: new RegExp(`^${tab}`) });
    expect(resTab.querySelector('.tab-mark')).not.toBeNull();
    const now = block(inTab(card, tab), title);
    expect(fact(now, label)).toBe(expected);
    const warn = within(now).getByText(note);
    expect(warn).toHaveClass('cb-warn');
  });
});

describe("a machine whose system killed a program for want of memory", () => {
  const SHORT = {
    en: 'The machine reported a shortage of memory. New agent programs wait, and what already runs there goes on.',
    ru: 'Машина сообщила о нехватке памяти. Новые программы агентов ждут, а то, что там уже работает, продолжается.',
  };
  const resources = async (language: 'en' | 'ru') => inTab(await open(), language === 'en' ? 'Resources' : 'Ресурсы');

  it.each(['en', 'ru'] as const)('says so under its resources in one plain line with no figures, in %s', async language => {
    show(language, { ...LAPTOP, load: { ...LAPTOP.load!, memoryShort: true } } as MachineView);
    const line = await within(await resources(language)).findByText(SHORT[language]);
    expect(line).toHaveClass('cb-warn');
    expect(line.textContent).not.toMatch(/\d/);
  });

  it('says nothing of it once a report finds no new kill', async () => {
    show('en', { ...LAPTOP, load: { ...LAPTOP.load!, memoryShort: false } } as MachineView);
    const card = await resources('en');
    expect(block(card, 'Now')).toBeInTheDocument();
    expect(within(card).queryByText(SHORT.en)).toBeNull();
  });
});
