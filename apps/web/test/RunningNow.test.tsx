import { render, screen, within } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { RunningNow } from '../src/ui/RunningNow';
import { LanguageProvider } from '../src/i18n';
import { fixedAt, ME, RUNNING_AGENTS } from './api-mock';
import { decl } from './css';

afterEach(() => localStorage.clear());

const PART = { kind: 'tests' as const, run: 1, task: null, part: 1, parts: 1, agent: 'Bruno', startedAt: null };

it.each([['en', 'Test runs'], ['ru', 'Прогоны тестов']])('names the test runs as a group of their own, in %s', (language, tests) => {
  localStorage.setItem('hh-lang', language);
  render(<LanguageProvider><RunningNow agents={[RUNNING_AGENTS[1]!]} parts={[PART]} me={ME} /></LanguageProvider>);
  const lists = screen.getAllByRole('list').map(list => list.getAttribute('aria-label'));
  expect(lists).toEqual(['Development', tests]);
});

/* The employees of every department in one grid (#2223): the company first, then the departments, each employee in the
   server's order, a department's name over its first cell only, and the busy ones told by the dot. */
it('puts every department in one grid, its name over its first cell, with no count and no fold', () => {
  fixedAt();
  const since = new Date(Date.now() - 12 * 60_000).toISOString();
  const dev = Array.from({ length: 8 }, (_, i) => ({ ...RUNNING_AGENTS[1]!, id: `d${i}`, name: `Dev ${i}`, busy: i === 7, since: i === 7 ? since : null }));
  const sales = Array.from({ length: 5 }, (_, i) => ({ ...dev[0]!, id: `s${i}`, name: `Sales ${i}`, department: { id: 'sales', name: 'Sales' } }));
  const ceo = { ...dev[0]!, id: 'o', name: 'Orchestrator', department: null, busy: true, since, withCeo: true };
  const { container } = render(<RunningNow agents={[...dev, ...sales, ceo]} me={ME} />);
  const lists = screen.getAllByRole('list');
  expect(lists.map(list => list.getAttribute('aria-label'))).toEqual(['Company', 'Development', 'Sales']);
  expect(within(lists[1]!).getAllByRole('listitem').map(cell => cell.querySelector('b')!.textContent)).toEqual(dev.map(agent => agent.name));
  expect([...container.querySelectorAll('.emp-cap')].map(cap => cap.textContent).filter(Boolean)).toEqual(['Company', 'Development', 'Sales']);
  expect(container.querySelectorAll('.emp')).toHaveLength(1);
  expect(screen.getAllByRole('img', { name: 'working' })).toHaveLength(2);
  expect(screen.getAllByRole('img', { name: 'free' })).toHaveLength(12);
  expect([...container.querySelectorAll('.emp-task')].map(task => task.textContent)).toEqual(['With you · 12 min', '12 min']);
  expect(screen.queryByRole('button', { name: /more|less/i })).toBeNull();
  expect(screen.queryByText(/14 agents/)).toBeNull();
});

it('hides with you from other people, shows task tooltips and role titles, and leaves untasked turns with just minutes', () => {
  fixedAt();
  const agents = [RUNNING_AGENTS[0]!, { ...RUNNING_AGENTS[0]!, id: 'other', name: 'Other', task: null, withCeo: true }];
  render(<RunningNow agents={agents} me={{ ...ME, person: { ...ME.person, isOwner: false } }} />);
  expect(screen.getByTitle('Checkout API')).toHaveTextContent('#12 · 12 min');
  expect(screen.getAllByText('Backend engineer')).toHaveLength(2);
  expect(screen.queryByText(/With you/)).not.toBeInTheDocument();
});

it('says the model and effort each agent runs with, its program only where asked, and opens it by the whole tile', () => {
  const agent = { ...RUNNING_AGENTS[1]!, model: 'claude-opus-5-5', modelName: 'Claude Opus 5.5', effort: 'high' };
  const view = render(<RunningNow agents={[agent]} me={ME} />);
  expect(view.container.querySelector('.emp-r3 .model-line')).toHaveTextContent('Claude Opus 5.5, high effort');
  expect(view.container.querySelector('.emp-r1 .pm')).toBeNull();
  expect(screen.getByRole('button', { name: `Open ${agent.name}` })).toHaveClass('emp-open');
  view.rerender(<RunningNow agents={[agent]} me={ME} marks />);
  expect(view.container.querySelector('.emp-r1 .pm')).not.toBeNull();
});

it('stands the parts of a tile in shared rows, and side by side where one or two fill a wide panel', () => {
  const { container } = render(<RunningNow agents={RUNNING_AGENTS} me={ME} />);
  expect(container.querySelector('.emp')).toHaveClass('few');
  expect(decl('.emp-cell', 'grid-template-rows')).toBe('subgrid');
  expect(decl('.emp-cell', 'grid-row')).toBe('span 4');
  expect(decl('.emp.few .emp-tile > .edge-in', 'display', 'panel (min-width: 1140px)')).toBe('flex');
});
