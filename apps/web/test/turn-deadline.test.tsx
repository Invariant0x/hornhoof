import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, onTestFinished } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import type { ApprovalPolicyView, TaskLine, TurnDeadline, TurnDeadlineCi, TurnPage, TurnView } from '../src/types';
import { ApprovalPolicy } from '../src/ui/ApprovalPolicy';
import { TurnsAndReleases } from '../src/ui/TurnsAndReleases';
import { mockApi, TASKS, TURN } from './api-mock';
import { fakeStream } from './fake-stream';

/* #2437: the card of a turn says when it is due; once past it, the task that releases what was accepted and why the release
   waits. A long turn shows its newest goals a page at a time. The people who run a department set how long its turn runs.
   Made-up work, times and checks. */
const SHA = 'b'.repeat(40);
const RUN = 'https://ci.example.test/acme/shop/runs/2437';
const goal = (number: number, over: Partial<TaskLine> = {}): TaskLine =>
  ({ ...TASKS[0]!, id: `g${number}`, number, title: `Goal ${number}`, brief: '', status: 'done', assignee: null, turn: 3, turnId: 'u3', parentId: null, ...over });
const goals = (top: number, count: number) => Array.from({ length: count }, (_, i) => goal(top - i));
const due = (over: Partial<TurnDeadline> = {}): TurnDeadline => ({ at: '2099-12-10T07:00:00.000Z', hours: 48, passed: false, task: null, ci: null, ...over });
const ci = (over: Partial<TurnDeadlineCi>): TurnDeadlineCi => ({ commit: SHA, state: 'green', line: 'Said.', at: '2099-12-10T07:05:00.000Z', ...over });
const turnWith = (deadline: TurnDeadline | null): TurnView => ({ ...TURN, messages: [], deadline });

/* pages: each page by its query, or how it reads now where it changes as goals join the turn. */
function openTurns(turn: TurnView, pages: Record<string, TurnPage | (() => TurnPage)>, tasks: TaskLine[] = [], language: 'en' | 'ru' = 'en') {
  localStorage.setItem('hh-lang', language);
  onTestFinished(() => localStorage.removeItem('hh-lang'));
  const calls = mockApi({
    'GET /api/turns': [200, { turns: [turn] }],
    ...Object.fromEntries(Object.entries(pages).map(([query, page]) => [`GET /api/turns/${turn.id}/tasks${query}`, typeof page === 'function' ? () => [200, page()] : [200, page]])),
  });
  const opened: string[] = [];
  render(
    <LanguageProvider>
      <TurnsAndReleases tasks={{ data: tasks, failure: null, load: () => {} }} places={undefined} rows={{ selected: null, onOpenTask: id => opened.push(id), place: () => '' }} />
    </LanguageProvider>,
  );
  return { calls, opened };
}

/* The block that says the turn is past its deadline, from its first line. */
const passedLine = (first: HTMLElement): HTMLElement => first.closest('.turn-deadline')!;

const NONE: Record<string, TurnPage> = { '': { tasks: [], next: null, total: 0 } };
const heading = 'Getting ready: turn 3, the release after v1.2.0';

describe('the deadline on the card of a turn (#2437)', () => {
  it('says when a turn is due, before it is', async () => {
    openTurns(turnWith(due()), NONE);
    expect(await screen.findByText(/^Released by .+, 48 hours after the turn opened\.$/)).toBeInTheDocument();
    expect(screen.queryByText(/Past its deadline/)).toBeNull();
  });

  it('says once past it which task releases it and why the release waits, with a link to the red check', async () => {
    const user = userEvent.setup();
    const { opened } = openTurns(turnWith(due({ passed: true, task: { id: 'x77', number: 77, status: 'working' }, ci: ci({ state: 'red', check: 'unit tests', url: RUN }) })), NONE);
    const said = passedLine(await screen.findByText(/^Past its deadline since .+, 48 hours after it opened: what was accepted goes out as a release now\.$/));
    expect(said.textContent).toContain('The release waits: CI is red on bbbbbbbb, check unit tests.');
    expect(within(said).getByRole('link', { name: en.tasks.board.deadline.ciLink })).toHaveAttribute('href', RUN);
    await user.click(within(said).getByRole('button', { name: 'Release task #77' }));
    expect(opened).toEqual(['x77']);
  });

  it.each([
    [ci({ state: 'pending', check: 'build', url: 'http://ci.example.test/acme/shop/runs/1' }), 'The release waits for CI on bbbbbbbb: build is still running.'],
    [ci({ state: 'absent' }), 'No CI run on bbbbbbbb yet: it starts as the release is recorded.'],
    [ci({ state: 'green' }), 'CI is green on bbbbbbbb: the release waits for its record and tag.'],
    [ci({ state: 'none' }), 'The repository has no CI: the release waits for its record and tag.'],
    [ci({ state: 'stripped', line: 'This commit keeps no workflow file.' }), 'The release waits: This commit keeps no workflow file.'],
  ])('says what CI said in words of its own (%#), and links no check that is no web address', async (said, words) => {
    openTurns(turnWith(due({ passed: true, ci: said })), NONE);
    const status = passedLine(await screen.findByText(/^Past its deadline/));
    expect(status.textContent).toContain(words);
    expect(status.textContent).toContain(en.tasks.board.deadline.noTask);
    expect(within(status).queryByRole('link')).toBeNull();
  });

  /* #2437 Security: a person who does not run the department reads what state CI is in, not the commit, the check or its link,
     which name the repository; the server sends them no more. */
  it.each([
    ['red', "The release waits: CI is red on the head of the turn's branch."],
    ['pending', "The release waits for CI on the head of the turn's branch."],
    ['absent', "No CI run on the head of the turn's branch yet: it starts as the release is recorded."],
    ['green', "CI is green on the head of the turn's branch: the release waits for its record and tag."],
    ['none', 'The repository has no CI: the release waits for its record and tag.'],
    ['stripped', "The release waits for the repository's CI."],
  ])('says only what state CI is in to a person who does not run the department (%s)', async (state, words) => {
    openTurns(turnWith(due({ passed: true, ci: { state, at: '2099-12-10T07:05:00.000Z' } })), NONE);
    const status = passedLine(await screen.findByText(/^Past its deadline/));
    expect(status.textContent).toContain(words);
    expect(status.textContent).not.toContain('undefined');
    expect(within(status).queryByRole('link')).toBeNull();
  });

  it('says it in Russian', async () => {
    openTurns(turnWith(due({ passed: true, ci: { state: 'red', at: '2099-12-10T07:05:00.000Z' } })), NONE, [], 'ru');
    expect(passedLine(await screen.findByText(/^Срок хода вышел/)).textContent).toContain('Выпуск ждет: CI красный на вершине ветки хода.');
    cleanup();
    openTurns(turnWith(due({ passed: true, task: { id: 'x77', number: 77, status: 'working' }, ci: ci({ state: 'red', check: 'unit tests', url: RUN }) })), NONE, [], 'ru');
    const said = passedLine(await screen.findByText(/^Срок хода вышел/));
    expect(said.textContent).toMatch(/Срок хода вышел .+, через 48 ч после начала: принятое выходит выпуском\./);
    expect(said.textContent).toContain('Выпуск ждет: CI красный на bbbbbbbb, проверка unit tests.');
    expect(within(said).getByRole('button', { name: 'Задача выпуска #77' })).toBeInTheDocument();
  });

  it('says nothing of a deadline for a turn without one, as from an older server', async () => {
    openTurns({ ...TURN, messages: [] }, NONE);
    expect(await screen.findByRole('region', { name: heading })).toBeInTheDocument();
    expect(screen.queryByText(/Released by|Past its deadline/)).toBeNull();
  });
});

describe('the goals of a long turn, a page at a time (#2437)', () => {
  it('shows the newest fifty of a thousand and brings older ones on ask, each once', async () => {
    const user = userEvent.setup();
    const { calls } = openTurns(turnWith(due()), {
      '': { tasks: goals(1000, 50), next: 951, total: 1000 },
      /* A goal accepted meanwhile pushed #951 onto the next page too. */
      '?before=951': { tasks: [goal(951), ...goals(950, 50)], next: 901, total: 1000 },
    });
    const next = await screen.findByRole('region', { name: heading });
    expect(await within(next).findByRole('listitem', { name: '#1000 Goal 1000' })).toBeInTheDocument();
    expect(within(next).getAllByRole('listitem')).toHaveLength(50);
    expect(within(next).getByRole('progressbar', { name: '1000 of 1000 goals done' })).toBeInTheDocument();
    await user.click(within(next).getByRole('button', { name: 'Show older goals (50 of 1000 shown)' }));
    expect(await within(next).findByRole('listitem', { name: '#901 Goal 901' })).toBeInTheDocument();
    expect(within(next).getAllByRole('listitem', { name: '#951 Goal 951' })).toHaveLength(1);
    expect(within(next).getAllByRole('listitem')).toHaveLength(100);
    expect(within(next).getByRole('button', { name: 'Show older goals (100 of 1000 shown)' })).toBeInTheDocument();
    expect(calls.filter(c => c.path.startsWith('/api/turns/u3/tasks')).map(c => c.path)).toContain('/api/turns/u3/tasks?before=951');
  });

  it('loses no goal between pages as a new one joins the turn: the older pages are read again from where the newest ends now', async () => {
    const user = userEvent.setup();
    const stream = fakeStream();
    let joined = false;
    openTurns(turnWith(due()), {
      '': () => (joined ? { tasks: goals(101, 50), next: 52, total: 101 } : { tasks: goals(100, 50), next: 51, total: 100 }),
      '?before=51': { tasks: goals(50, 50), next: null, total: 100 },
      '?before=52': { tasks: goals(51, 50), next: 2, total: 101 },
    });
    const next = await screen.findByRole('region', { name: heading });
    await user.click(await within(next).findByRole('button', { name: 'Show older goals (50 of 100 shown)' }));
    expect(await within(next).findByRole('listitem', { name: '#1 Goal 1' })).toBeInTheDocument();
    joined = true;
    stream.send({ type: 'task', id: 'g101' });
    expect(await within(next).findByRole('listitem', { name: '#101 Goal 101' })).toBeInTheDocument();
    /* #51 left the newest page for the next one, and the next one shows it. */
    expect(await within(next).findByRole('listitem', { name: '#51 Goal 51' })).toBeInTheDocument();
    expect(within(next).getAllByRole('listitem')).toHaveLength(100);
    expect(within(next).getByRole('button', { name: 'Show older goals (100 of 101 shown)' })).toBeInTheDocument();
  });

  it('says so when an older page cannot be read, and keeps the goals it shows', async () => {
    const user = userEvent.setup();
    openTurns(turnWith(due()), { '': { tasks: goals(1000, 50), next: 951, total: 1000 } });
    const next = await screen.findByRole('region', { name: heading });
    await user.click(await within(next).findByRole('button', { name: 'Show older goals (50 of 1000 shown)' }));
    expect(await within(next).findByRole('alert')).toBeInTheDocument();
    expect(within(next).getAllByRole('listitem')).toHaveLength(50);
    expect(within(next).getByRole('button', { name: 'Show older goals (50 of 1000 shown)' })).toBeEnabled();
  });

  it('pages the tasks the screen has where the server pages none, and says no failure of it', async () => {
    const user = userEvent.setup();
    openTurns(turnWith(due()), {}, goals(60, 60));
    const next = await screen.findByRole('region', { name: heading });
    expect(await within(next).findByRole('listitem', { name: '#60 Goal 60' })).toBeInTheDocument();
    expect(within(next).getAllByRole('listitem')).toHaveLength(50);
    await user.click(within(next).getByRole('button', { name: 'Show older goals (50 of 60 shown)' }));
    expect(within(next).getAllByRole('listitem')).toHaveLength(60);
    expect(within(next).queryByRole('button', { name: /Show older goals/ })).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('names the button in Russian', async () => {
    openTurns(turnWith(due()), { '': { tasks: goals(1000, 50), next: 951, total: 1000 } }, [], 'ru');
    expect(await screen.findByRole('button', { name: 'Показать более ранние цели (показано 50 из 1000)' })).toBeInTheDocument();
  });
});

describe('how long a turn of a department runs (#2437)', () => {
  const POLICY = '/api/departments/d2/approval-policy';
  const view = (over: Partial<ApprovalPolicyView> = {}): ApprovalPolicyView =>
    ({ departmentId: 'd2', owner: null, canSetOwner: false, canChangePolicy: true, candidates: [], rules: [], turnHours: { hours: 48, set: false, min: 12, max: 336 }, ...over });

  function openPolicy(shown: ApprovalPolicyView, language: 'en' | 'ru' = 'en') {
    localStorage.setItem('hh-lang', language);
    onTestFinished(() => localStorage.removeItem('hh-lang'));
    const calls = mockApi({
      [`GET ${POLICY}`]: [200, shown],
      [`PUT ${POLICY}/turn-hours`]: (body: unknown) => {
        const { hours } = body as { hours: number | null };
        return [200, view({ turnHours: { hours: hours ?? 48, set: hours !== null, min: 12, max: 336 } })];
      },
    });
    render(<LanguageProvider><ApprovalPolicy departmentId="d2" /></LanguageProvider>);
    return calls;
  }

  it('lets the people who run it set 12 to 336 hours, and go back to the default', async () => {
    const user = userEvent.setup();
    const calls = openPolicy(view());
    const t = en.dept.approvals.turnHours;
    const group = await screen.findByRole('group', { name: t.title });
    const hours = within(group).getByRole('spinbutton', { name: t.label(12, 336) });
    const save = within(group).getByRole('button', { name: en.common.save });
    expect(save).toBeDisabled();
    expect(within(group).queryByRole('button', { name: t.reset })).toBeNull();
    for (const wrong of ['11', '337', '24.5', '']) {
      await user.clear(hours);
      if (wrong) await user.type(hours, wrong);
      expect(save).toBeDisabled();
    }
    await user.clear(hours);
    await user.type(hours, '24');
    await user.click(save);
    expect(await within(group).findByRole('button', { name: t.reset })).toBeInTheDocument();
    expect(within(group).getByRole('spinbutton', { name: t.label(12, 336) })).toHaveValue(24);
    await user.click(within(group).getByRole('button', { name: t.reset }));
    expect(await within(group).findByRole('spinbutton', { name: t.label(12, 336) })).toHaveValue(48);
    expect(calls.filter(c => c.method === 'PUT').map(c => c.body)).toEqual([{ hours: 24 }, { hours: null }]);
  });

  it('says it in words to everyone else, and shows nothing where the department runs no turns', async () => {
    openPolicy(view({ canChangePolicy: false, turnHours: { hours: 72, set: true, min: 12, max: 336 } }), 'ru');
    const group = await screen.findByRole('group', { name: ru.dept.approvals.turnHours.title });
    expect(within(group).getByText(ru.dept.approvals.turnHours.state(72))).toBeInTheDocument();
    expect(within(group).queryByRole('spinbutton')).toBeNull();
  });

  it('shows no turn length for a department that runs no turns', async () => {
    openPolicy(view({ turnHours: null }));
    expect(await screen.findByText(en.dept.approvals.defaultHint)).toBeInTheDocument();
    expect(screen.queryByRole('group', { name: en.dept.approvals.turnHours.title })).toBeNull();
  });
});
