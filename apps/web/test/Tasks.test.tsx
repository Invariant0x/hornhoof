import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Shell } from '../src/screens/Shell';
import type { ComputerAccessDecision, Me, Org, ProposalDecision } from '../src/types';
import { accessView, CARD, CLOSED_TASKS, decisions, DEV_ORG, FINISHED_TURN, ME, mockApi, REQUESTS, ROSTER, TASK_DETAIL, TASKS, TURN } from './api-mock';
import { fakeStream } from './fake-stream';
import { taskRoute } from './task-route';

const ALL = '/api/tasks?status=all';
const PLANNED = { ...TASKS[1]!, id: 't14', number: 14, title: 'Refund button', brief: '', status: 'open' as const, assignee: null, turn: null };
const SUBTASK = { ...TASKS[1]!, id: 't13', number: 13, title: 'Card form', brief: '', status: 'open' as const, parentId: 't12' };
const CHECKING_CART = { ...TASKS[1]!, status: 'review' as const, assignee: TASKS[0]!.assignee, echelons: taskRoute('review', TASKS[0]!.assignee!.id) };

function shell(routes: Record<string, unknown> = {}, me: Me = ME) {
  const calls = mockApi({
    'GET /api/org': [200, DEV_ORG],
    'GET /api/agents/orchestrator': [200, { ...CARD, id: 'a1', kind: 'orchestrator', name: 'Orchestrator', role: null, department: null }],
    'GET /api/requests': [200, decisions(REQUESTS)],
    'GET /api/turns': [200, { turns: [FINISHED_TURN, TURN] }],
    [`GET ${ALL}`]: [200, { tasks: [...TASKS, SUBTASK, PLANNED, { ...CLOSED_TASKS[0]!, turn: 2 }] }],
    ...(routes as Record<string, [number, unknown]>),
  });
  render(
    <LanguageProvider>
      <Shell me={me} onSignOut={() => {}} />
    </LanguageProvider>,
  );
  return calls;
}

async function openTasks(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole('button', { name: /^Tasks/ }));
  return screen.findByRole('heading', { level: 1, name: 'Tasks' });
}

describe('the tracker', () => {
  it('counts what waits for people in the navigation', async () => {
    shell();
    expect(await screen.findByRole('button', { name: 'Tasks, 2 waiting for you' })).toBeInTheDocument();
  });

  it('opens the orchestrator to write to him, for people who see the whole company', async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/agents/orchestrator/events?last=300': [200, { events: [], state: { ready: true, reason: null, busy: false, runningJobId: null, queued: 0 } }] });
    await openTasks(user);
    await user.click(screen.getByRole('button', { name: 'Write to the orchestrator' }));
    expect(await screen.findByRole('complementary', { name: /Orchestrator/ })).toBeInTheDocument();
  });

  it('asks people with part of the company to write to nobody from here', async () => {
    const user = userEvent.setup();
    shell({}, { ...ME, person: { ...ME.person, scopeKind: 'listed', isOwner: false } });
    await openTasks(user);
    expect(screen.queryByRole('button', { name: 'Write to the orchestrator' })).not.toBeInTheDocument();
  });

  it('says what to do when nothing is in progress and there is no turn yet', async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/turns': [200, { turns: [] }], [`GET ${ALL}`]: [200, { tasks: [] }] });
    await openTasks(user);
    expect(await screen.findByText(/Nothing is in progress here/)).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Turns and releases' }));
    expect(screen.getByText(/No turns and no tasks yet/)).toBeInTheDocument();
  });

  it('answers a question and takes it off the list', async () => {
    const user = userEvent.setup();
    let answered = false;
    const calls = shell({
      'GET /api/requests': () => [200, decisions(answered ? REQUESTS.slice(1) : REQUESTS)],
      'POST /api/requests/r1': () => {
        answered = true;
        return [200, { request: { id: 'r1', status: 'answered' } }];
      },
    });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    const question = within(waiting).getByRole('article', { name: /#9/ });
    /* Until the orchestrator puts it into plain words, the agent's own words stand. */
    expect(question).toHaveTextContent('Stripe or Adyen?');
    expect(question).toHaveTextContent('Dana');
    expect(within(question).queryByText('In more detail')).toBeNull();
    await user.type(within(question).getByLabelText('Your answer'), 'Stripe');
    await user.click(within(question).getByRole('button', { name: 'Send answer' }));
    expect(calls.find(c => c.path === '/api/requests/r1')?.body).toEqual({ answer: 'Stripe' });
    await waitFor(() => expect(within(waiting).queryByRole('article', { name: /#9/ })).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Tasks, 1 waiting for you' })).toBeInTheDocument();
  });

  it('says the orchestrator is putting a question into plain words while it is on it', async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/requests': [200, decisions([{ ...REQUESTS[0]!, explaining: true }, REQUESTS[1]])] });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('article', { name: /#9/ })).toHaveTextContent('The orchestrator is writing this up in plain words.');
    expect(within(waiting).getByRole('article', { name: /#10/ })).not.toHaveTextContent('plain words');
  });

  it('offers the ways an agent gives to pick from, with their pictures and a link to the work, and sends the pick', async () => {
    const user = userEvent.setup();
    const choice = {
      ...REQUESTS[0]!,
      id: 'r4',
      kind: 'choice' as const,
      text: 'Which logo?',
      images: ['p0'],
      options: [
        { label: 'Round', image: 'p1' },
        { label: 'Square', image: null },
      ],
      link: 'https://preview.example.com/logo',
      task: { ...REQUESTS[0]!.task, id: 't11', number: 11, title: 'Logo' },
    };
    const calls = shell({ 'GET /api/requests': [200, decisions([choice])], 'POST /api/requests/r4': [200, { request: { id: 'r4', status: 'answered' } }] });
    await openTasks(user);
    const asked = within(screen.getByRole('region', { name: 'Waiting for you' })).getByRole('article', { name: /#11/ });
    const materials = within(asked).getByRole('region', { name: 'Materials' });
    const options = within(asked).getAllByRole('listitem');
    expect(options).toHaveLength(2);
    expect(options[0]).toHaveTextContent('Round');
    expect(options[1]).toHaveTextContent('Square');
    const commonPicture = within(materials).getByRole('button', { name: 'Open material: Picture 1 (Image)' });
    const optionPicture = within(options[0]!).getByRole('button', { name: 'Open material: Picture 1 (Image)' });
    for (const [opener, source] of [[commonPicture, '/api/attachments/p0'], [optionPicture, '/api/attachments/p1']] as const) {
      await user.click(opener);
      const viewer = await screen.findByRole('dialog', { name: 'Picture 1' });
      expect(within(viewer).getByRole('img', { name: 'Picture 1' })).toHaveAttribute('src', source);
      await user.click(within(viewer).getByRole('button', { name: 'Close' }));
    }
    await user.click(within(materials).getByRole('button', { name: 'Open material: See the work (Link)' }));
    const linkViewer = await screen.findByRole('dialog', { name: 'See the work' });
    expect(within(linkViewer).getByRole('link', { name: 'Open link' })).toHaveAttribute('href', 'https://preview.example.com/logo');
    await user.click(within(linkViewer).getByRole('button', { name: 'Close' }));
    expect(calls.filter(c => c.path === '/api/requests/r4')).toHaveLength(0);
    /* A pick is made here only: words to the agent answer a question, not a choice. */
    expect(screen.getByRole('region', { name: 'Waiting for you' })).not.toHaveTextContent(/window or terminal/);
    await user.click(within(options[1]!).getByRole('button', { name: 'Choose option 2' }));
    expect(calls.filter(c => c.path === '/api/requests/r4')).toHaveLength(1);
    expect(calls.find(c => c.path === '/api/requests/r4')?.body).toEqual({ pick: 1 });
  });

  it('shows the exact commit an approval is for, with Approve and Decline', async () => {
    const user = userEvent.setup();
    const calls = shell({ 'POST /api/requests/r2': [200, { request: { id: 'r2', status: 'approved' } }] });
    await openTasks(user);
    const approval = within(screen.getByRole('region', { name: 'Waiting for you' })).getByRole('article', { name: /#10/ });
    expect(approval).toHaveTextContent('a'.repeat(40));
    expect(within(approval).getByRole('button', { name: 'Decline' })).toBeInTheDocument();
    await user.click(within(approval).getByRole('button', { name: 'Approve' }));
    expect(calls.find(c => c.path === '/api/requests/r2')?.body).toEqual({ approve: true });
  });

  it('shows a commit waiting for approval to people with part of the company, without letting them approve it', async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/requests': [200, decisions([REQUESTS[0]!, { ...REQUESTS[1]!, canAnswer: false }])] }, { ...ME, person: { ...ME.person, scopeKind: 'listed', isOwner: false } });
    await openTasks(user);
    const approval = within(screen.getByRole('region', { name: 'Waiting for you' })).getByRole('article', { name: /#10/ });
    expect(approval).toHaveTextContent('a'.repeat(40));
    expect(approval).toHaveTextContent('Decided by the CEO or the CEO delegate.');
    expect(within(approval).queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    expect(within(approval).queryByRole('button', { name: 'Decline' })).not.toBeInTheDocument();
  });

  it('fetches the tasks again when one changes', async () => {
    const user = userEvent.setup();
    const stream = fakeStream();
    let moved = false;
    shell({ [`GET ${ALL}`]: () => [200, { tasks: moved ? [CHECKING_CART] : TASKS }] });
    await openTasks(user);
    moved = true;
    stream.send({ type: 'task', id: 't11' });
    await waitFor(() => expect(screen.getByRole('article', { name: /#11/ })).toHaveTextContent('Assignee: Rita'));
    expect(screen.getByRole('article', { name: /#11/ })).toHaveTextContent('In review');
  });

  it('keeps the newest list when an older answer comes after it', async () => {
    const user = userEvent.setup();
    const stream = fakeStream();
    let moved = false;
    let hold = false;
    let late = () => {};
    shell({
      [`GET ${ALL}`]: () => {
        const reply: [number, unknown] = [200, { tasks: moved ? [CHECKING_CART] : TASKS }];
        if (!hold) return reply;
        hold = false;
        return new Promise(resolve => (late = () => resolve(reply)));
      },
    });
    await openTasks(user);
    hold = true;
    stream.send({ type: 'task', id: 't11' });
    moved = true;
    stream.send({ type: 'task', id: 't11' });
    await waitFor(() => expect(screen.getByRole('article', { name: /#11/ })).toHaveTextContent('Assignee: Rita'));
    await act(async () => {
      late();
      /* One turn of the event loop: the older answer's promise chain has no timer in it, so it has run its course. */
      await new Promise(r => setImmediate(r));
    });
    expect(screen.getByRole('article', { name: /#11/ })).toHaveTextContent('Assignee: Rita');
    expect(screen.getByRole('article', { name: /#11/ })).toHaveTextContent('In review');
  });
});

/* The cards of what a search found, without the related tasks folded in them. */
const taskRows = (found: HTMLElement) => within(found).getAllByRole('article').filter(card => !card.classList.contains('sub'));

describe('task search', () => {
  const archived = { ...PLANNED, id: 'abcdef14-1234-4567-8901-123456789abc', status: 'done', turn: 2 };
  const mention = { ...SUBTASK, title: 'Notes for #14', brief: 'Check 14 payments.' };

  it.each(['14', '#14'])('puts the exact task number first for %s, ahead of word matches', async query => {
    const user = userEvent.setup();
    shell({ [`GET ${ALL}`]: [200, { tasks: [mention, { ...PLANNED, id: 't114', number: 114 }, archived] }] });
    await openTasks(user);
    await user.type(screen.getByRole('searchbox', { name: 'Search tasks' }), query);
    const results = screen.getByRole('region', { name: 'Search results' });
    const matches = taskRows(results);
    expect(matches).toHaveLength(2);
    expect(matches[0]).toHaveAccessibleName('#14 Refund button');
    expect(matches[0]).toBeVisible();
    expect(matches[1]).toHaveAccessibleName('#13 Notes for #14');
    expect(within(results).queryByRole('article', { name: /#114/ })).not.toBeInTheDocument();
  });

  it.each(['abcdef14-1234-4567-8901-123456789abc', 'ABCDEF14'])('finds a task by its id or prefix: %s', async query => {
    const user = userEvent.setup();
    shell({ [`GET ${ALL}`]: [200, { tasks: [...TASKS, archived] }] });
    await openTasks(user);
    await user.type(screen.getByRole('searchbox', { name: 'Search tasks' }), query);
    const results = screen.getByRole('region', { name: 'Search results' });
    expect(taskRows(results)).toHaveLength(1);
    expect(within(results).getByRole('article', { name: /#14 Refund button/ })).toBeVisible();
  });

  it('does not use id prefixes shorter than eight characters', async () => {
    const user = userEvent.setup();
    shell({ [`GET ${ALL}`]: [200, { tasks: [archived] }] });
    await openTasks(user);
    await user.type(screen.getByRole('searchbox', { name: 'Search tasks' }), 'abcdef1');
    expect(screen.getByRole('status')).toHaveTextContent('No tasks found');
  });

  it.each([
    ['  CHECKOUT   payments  ', 'Checkout API'],
    ['ОпЛаТа карта', 'Оплата заказа'],
  ])('requires every word across the title and brief, ignoring case: %s', async (query, title) => {
    const user = userEvent.setup();
    const russian = { ...PLANNED, title: 'Оплата заказа', brief: 'Банковская карта', status: 'cancelled' };
    shell({ [`GET ${ALL}`]: [200, { tasks: [...TASKS, russian] }] });
    await openTasks(user);
    await user.type(screen.getByRole('searchbox', { name: 'Search tasks' }), query);
    const results = screen.getByRole('region', { name: 'Search results' });
    expect(taskRows(results)).toHaveLength(1);
    expect(within(results).getByRole('article', { name: new RegExp(title) })).toBeVisible();
  });

  it('shows no matches without changing the decisions waiting for the person', async () => {
    const user = userEvent.setup();
    shell();
    await openTasks(user);
    await user.type(screen.getByRole('searchbox', { name: 'Search tasks' }), 'Checkout missing');
    expect(screen.getByRole('status')).toHaveTextContent('No tasks found');
    expect(screen.queryByRole('article', { name: /#12 Checkout API/ })).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Waiting for you' })).toHaveTextContent('Stripe or Adyen?');
  });

});

/* Development with Dan as its only person; Ivan, the CEO, and Maria, a deputy, sit next to the hub. */
const DAN = { id: 'p4', name: 'Dan', email: 'dan@acme.com', title: '', status: 'active' as const, isOwner: false, access: { whole: false, departments: [{ id: 'd2', name: 'Development' }], teams: [] } };
const counted = (counts: Record<string, number>): Org => ({
  ...DEV_ORG,
  people: DEV_ORG.people.map(p => ({ ...p, pendingDecisions: counts[p.id] ?? 0 })),
  departments: [{ ...DEV_ORG.departments[0]!, people: [{ ...DAN, pendingDecisions: counts.p4 ?? 0 }] }],
});
const AT = '2026-11-02T12:00:00.000Z';
const STRUCTURE: ProposalDecision = { id: 'pr1', kind: 'structure', agent: { id: 'a1', name: 'Orchestrator' }, department: null, brief: 'Add Support.', items: [{ template: 'support', checked: true, note: 'Answers customers.' }], at: AT, ownerPersonId: 'p1', canAnswer: true };
const SERVER_ACCESS = accessView('the company server', { asked: { reason: 'Inspect disk space.', at: AT }, machine: { id: 'm-server', hostname: '', role: 'data', data: true } });
const COMPUTER: ComputerAccessDecision = { kind: 'computer_access', id: 'm-server', agent: { id: 'a1', name: 'Orchestrator' }, ownerPersonId: 'p1', canAnswer: true, at: AT, view: SERVER_ACCESS };

describe('the decisions of one person', () => {
  it("open from that person's card on the map, with a filter one can see and take off", async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/org': [200, counted({ p1: 1, p4: 1 })], 'GET /api/requests': [200, decisions([{ ...REQUESTS[0]!, ownerPersonId: 'p4' }, REQUESTS[1]!])] });
    await user.click(await screen.findByRole('button', { name: 'Dan: 1 decision waits' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Tasks' })).toBeInTheDocument();
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByText('Decisions for Dan')).toBeInTheDocument();
    expect(within(waiting).getAllByRole('article').map(a => a.getAttribute('aria-label'))).toEqual(['#9 Pick a payment provider']);
    await user.click(within(waiting).getByRole('button', { name: "Show everyone's decisions" }));
    expect(within(waiting).getAllByRole('article')).toHaveLength(2);
    expect(within(waiting).queryByText('Decisions for Dan')).not.toBeInTheDocument();
  });

  it('say plainly when nothing waits for that person, and give way to all of them when Tasks is opened by hand', async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/org': [200, counted({ p1: 2 })] });
    await user.click(await screen.findByRole('button', { name: 'Maria: no decisions wait' }));
    const waiting = await screen.findByRole('region', { name: 'Waiting for you' });
    expect(waiting).toHaveTextContent('Decisions for Maria');
    expect(waiting).toHaveTextContent('Nothing waits for a decision from Maria.');
    await user.click(screen.getByRole('button', { name: 'Map' }));
    await user.click(screen.getByRole('button', { name: /^Tasks/ }));
    expect(await within(await screen.findByRole('region', { name: 'Waiting for you' })).findAllByRole('article')).toHaveLength(2);
    expect(screen.queryByText('Decisions for Maria')).not.toBeInTheDocument();
  });

  it("include the orchestrator's card and his request for the computer, counted in the navigation and answered with their own buttons", async () => {
    const user = userEvent.setup();
    let asked = true;
    const calls = shell({
      'GET /api/requests': () => [200, decisions(REQUESTS, { proposals: [STRUCTURE], machineAccess: asked ? [COMPUTER] : [] })],
      'POST /api/machines/m-server/access/open': () => {
        asked = false;
        return [200, { ...SERVER_ACCESS, until: '2099-11-03T12:00:00.000Z', asked: null }];
      },
    });
    expect(await screen.findByRole('button', { name: 'Tasks, 4 waiting for you' })).toBeInTheDocument();
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('heading', { name: 'Company structure' })).toBeInTheDocument();
    expect(within(waiting).getByRole('button', { name: 'Create departments (1)' })).toBeInTheDocument();
    const computer = within(waiting).getByRole('region', { name: "The orchestrator asks for access to the server's computer" });
    expect(computer).toHaveTextContent('Inspect disk space.');
    /* What opening gives stands under the request: here the company's data, on a system the server did not name. */
    expect(computer).toHaveTextContent("Open access lets the orchestrator change anything on the server's computer, the company's data included.");
    await user.click(within(computer).getByRole('button', { name: "Open access to the server's computer for 1 hour" }));
    expect(calls).toContainEqual({ method: 'POST', path: '/api/machines/m-server/access/open', body: { scope: 'orchestrator', duration: '1h' } });
    expect(await screen.findByRole('button', { name: 'Tasks, 3 waiting for you' })).toBeInTheDocument();
    expect(within(waiting).queryByRole('region', { name: /asks for access/ })).not.toBeInTheDocument();
  });

  it("show the CEO's merge card", async () => {
    const user = userEvent.setup();
    let open = 1;
    const calls = shell({
      'GET /api/requests': () => [200, decisions([], { merges: open ? [{ id: 'm1', label: 'the database from before the restore of 10 Nov 08:00 UTC', after: '2026-11-10T08:00:00.000Z', open, ownerPersonId: 'p1' }] : [] })],
      'GET /api/merges/m1/conflicts': () => [200, { conflicts: open ? [{
        id: 'c1', merge: 'm1', label: 'x', table: 'people', topic: 'people', what: 'Maria (maria@acme.test)', kind: 'differs', cols: ['name'],
        here: { name: '"Maria Here"' }, there: { name: '"Maria There"' }, at: null, task: null, whose: 'ceo', picked: null,
      }] : [] }],
      'POST /api/merges/pick': () => {
        open = 0;
        return [200, { settled: 1, here: 1, there: 0, refused: [], tasks: [] }];
      },
    });
    expect(await screen.findByRole('button', { name: 'Tasks, 1 waiting for you' })).toBeInTheDocument();
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    const card = await within(waiting).findByRole('region', { name: /^What came after / });
    expect(card).toHaveTextContent('1 change about people, access, plans, machines or protected records needs you.');
    await user.click(await within(card).findByRole('button', { name: 'Keep here' }));
    expect(calls).toContainEqual({ method: 'POST', path: '/api/merges/pick', body: { ids: ['c1'], take: 'here' } });
    /* Settled, the card goes with the count. */
    await waitFor(() => expect(within(waiting).queryByRole('region', { name: /^What came after / })).not.toBeInTheDocument());
  });

  it('show the rest of what waits from a server that knows no machine requests yet', async () => {
    const user = userEvent.setup();
    /* What a server of before answers: one request for the computer under the old key, and none under the new. */
    const { machineAccess: _none, ...older } = decisions(REQUESTS, { proposals: [STRUCTURE] });
    void _none;
    shell({ 'GET /api/requests': [200, { ...older, computerAccess: { kind: 'computer_access', id: 'server', view: { available: true, until: null, asked: { reason: 'Old.', at: AT } } } }] });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('heading', { name: 'Company structure' })).toBeInTheDocument();
    expect(within(waiting).queryByRole('region', { name: /asks for access/ })).not.toBeInTheDocument();
  });

  it('show a card for each machine the orchestrator asks for, and answer each on its own machine', async () => {
    const user = userEvent.setup();
    const mac = accessView('office-pc', { asked: { reason: 'Clean Docker images.', at: AT }, machine: { os: 'darwin' } });
    const calls = shell({
      'GET /api/requests': [200, decisions([], { machineAccess: [COMPUTER, { ...COMPUTER, id: 'm-office-pc', view: mac }] })],
      'POST /api/machines/m-office-pc/access/decline': [200, { ...mac, asked: null }],
    });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('region', { name: "The orchestrator asks for access to the server's computer" })).toHaveTextContent('Inspect disk space.');
    const second = within(waiting).getByRole('region', { name: 'The orchestrator asks for access to office-pc' });
    expect(second).toHaveTextContent('Clean Docker images.');
    expect(second).toHaveTextContent("On a Mac this reaches Docker's Linux system, not macOS itself.");
    await user.click(within(second).getByRole('button', { name: 'Not now' }));
    await waitFor(() => expect(calls).toContainEqual({ method: 'POST', path: '/api/machines/m-office-pc/access/decline', body: undefined }));
    expect(calls.some(call => call.path.startsWith('/api/machines/m-server/access'))).toBe(false);
  });

  it("show a card to hire into a department under the department's name, and say why the computer could not be opened", async () => {
    const user = userEvent.setup();
    const staff: ProposalDecision = { ...STRUCTURE, id: 'pr2', kind: 'staff', department: { id: 'd2', name: 'development' }, brief: 'Hire a reviewer.', items: [{ role: 'DEV-BE', name: 'Reviewer' }] };
    shell({
      'GET /api/requests': [200, decisions([], { proposals: [staff], machineAccess: [COMPUTER] })],
      'GET /api/departments/d2/roster': [200, ROSTER],
      'POST /api/machines/m-server/access/open': [409, { error: { code: 'conflict', message: "Hornhoof cannot reach the server's computer now: its core has not answered for a minute.", reason: 'machine_unreachable' } }],
    });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('heading', { name: 'Hiring for Development' })).toBeInTheDocument();
    expect(within(waiting).getByText('Hire a reviewer.')).toBeInTheDocument();
    await user.click(within(waiting).getByRole('button', { name: "Open access to the server's computer for 1 hour" }));
    expect(await within(waiting).findByRole('alert')).toHaveTextContent('Hornhoof cannot reach this machine now: its core has not answered for a minute.');
  });

  it("show the CEO's own filter with the computer, and another person's without it", async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/org': [200, counted({ p1: 3, p4: 1 })], 'GET /api/requests': [200, decisions([{ ...REQUESTS[0]!, ownerPersonId: 'p4' }, REQUESTS[1]!], { proposals: [STRUCTURE], machineAccess: [COMPUTER] })] });
    await user.click(await screen.findByRole('button', { name: 'Ivan: 3 decisions wait' }));
    const waiting = await screen.findByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getAllByRole('article').map(a => a.getAttribute('aria-label'))).toEqual(['#10 Payments']);
    expect(within(waiting).getByRole('region', { name: /asks for access/ })).toBeInTheDocument();
    expect(within(waiting).getByRole('heading', { name: 'Company structure' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Map' }));
    await user.click(await screen.findByRole('button', { name: 'Dan: 1 decision waits' }));
    const his = await screen.findByRole('region', { name: 'Waiting for you' });
    expect(within(his).queryByRole('region', { name: /asks for access/ })).not.toBeInTheDocument();
    expect(within(his).queryByRole('heading', { name: 'Company structure' })).not.toBeInTheDocument();
  });

  it('fetch again when who decides may have moved, or the request for the computer changed', async () => {
    const stream = fakeStream();
    let total = 1;
    shell({ 'GET /api/requests': () => [200, decisions(REQUESTS.slice(0, total))] });
    expect(await screen.findByRole('button', { name: 'Tasks, 1 waiting for you' })).toBeInTheDocument();
    total = 2;
    stream.send({ type: 'org' });
    expect(await screen.findByRole('button', { name: 'Tasks, 2 waiting for you' })).toBeInTheDocument();
    total = 0;
    stream.send({ type: 'computer' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Tasks' })).toBeInTheDocument());
  });
});

describe('decisions read failure', () => {
  it('keeps the shown requests and retries the failed read', async () => {
    const user = userEvent.setup();
    let broken = false;
    const stream = fakeStream();
    const calls = shell({
      'GET /api/requests': () => (broken ? [503, { error: { code: 'unavailable', message: 'Hornhoof is busy.' } }] : [200, decisions(REQUESTS)]),
    });
    await openTasks(user);
    const waiting = screen.getByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByRole('article', { name: /#9/ })).toBeInTheDocument();
    broken = true;
    stream.send({ type: 'requests' });
    await expect.poll(() => calls.filter(c => c.path === '/api/requests').length).toBeGreaterThanOrEqual(2);
    expect(await within(waiting).findByRole('alert')).toHaveTextContent('Hornhoof is busy.');
    expect(within(waiting).getByRole('article', { name: /#9/ })).toBeInTheDocument();
    broken = false;
    await user.click(within(waiting).getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(within(waiting).queryByRole('alert')).not.toBeInTheDocument());
    expect(within(waiting).getByRole('article', { name: /#9/ })).toBeInTheDocument();
    expect(calls.filter(c => c.path === '/api/requests').length).toBeGreaterThanOrEqual(3);
  });
});

/* The screen answers at a glance where the person is needed (the Design department's review of the tracker, #889). */
describe('the tracker at a glance', () => {
  it.each([
    ['en', /^Tasks/, 'At a glance', ['1 Waiting for your answer', '1 Going on now', '2 Ready for release']],
    ['ru', /^Задачи/, 'Коротко', ['1 Ждут вашего ответа', '1 Идут сейчас', '2 Готово к выпуску']],
  ])('counts under the heading what waits for the answer of the person, what goes on now and what is ready for release (%s)', async (lang, tasks, label, tiles) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      shell({});
      await user.click(await screen.findByRole('button', { name: tasks }));
      const summary = await screen.findByRole('list', { name: label });
      await waitFor(() => expect(within(summary).getAllByRole('listitem').map(tile => tile.textContent)).toEqual(tiles));
      expect(within(summary).getAllByRole('listitem')[0]).toHaveClass('you');
      expect(within(summary).getAllByRole('listitem')[0]).not.toHaveClass('calm');
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it.each([
    ['en', /^Tasks/, 'At a glance', '0 Nothing waits for your answer'],
    ['ru', /^Задачи/, 'Коротко', '0 Вашего ответа ничего не ждет'],
  ])('says calmly when nothing waits for the answer of the person (%s)', async (lang, tasks, label, calm) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      shell({ 'GET /api/requests': [200, decisions([])] });
      await user.click(await screen.findByRole('button', { name: tasks }));
      const first = within(await screen.findByRole('list', { name: label })).getAllByRole('listitem')[0]!;
      await waitFor(() => expect(first).toHaveTextContent(calm));
      expect(first).toHaveClass('calm');
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it.each([
    ['en', /^Tasks/, 'Work of the departments', 'Waiting for your answer', 'Open task', 'Waiting for you'],
    ['ru', /^Задачи/, 'Работа отделов', 'Ждет вашего ответа', 'Открыть задачу', 'Ждут вас'],
  ])('puts first the goal that waits for the answer of the person, framed and marked, with a way to open it and its question only in what waits for the person (%s)', async (lang, tasks, board, mark, open, waiting) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      shell({ 'GET /api/tasks/t9': [200, { task: { ...TASK_DETAIL, id: 't9', number: 9, title: 'Pick a payment provider', parentId: null } }] });
      await user.click(await screen.findByRole('button', { name: tasks }));
      const work = await screen.findByRole('region', { name: board });
      const cards = await within(work).findAllByRole('article');
      expect(cards[0]).toHaveAccessibleName('#9 Pick a payment provider');
      expect(cards[0]).toHaveClass('you');
      expect(cards[0]).toHaveTextContent(mark);
      expect(cards[0]).not.toHaveTextContent('Stripe or Adyen?');
      expect(within(cards[0]!).queryByRole('group')).not.toBeInTheDocument();
      expect(screen.getByRole('region', { name: waiting })).toHaveTextContent('Stripe or Adyen?');
      expect(within(cards[1]!).queryByRole('button', { name: open })).not.toBeInTheDocument();
      await user.click(within(cards[0]!).getByRole('button', { name: open }));
      expect(await screen.findByRole('complementary', { name: '#9 Pick a payment provider' })).toBeInTheDocument();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('frames a goal whose related task asks the person, and opens that task to answer', async () => {
    const user = userEvent.setup();
    const onSub = { ...REQUESTS[0]!, id: 'r3', text: 'Which card brands?', task: { id: 't13', number: 13, title: 'Card form', department: { id: 'd2', name: 'Development' } } };
    const calls = shell({ 'GET /api/requests': [200, decisions([onSub])], 'GET /api/tasks/t13': [200, { task: { ...TASK_DETAIL, id: 't13', number: 13, title: 'Card form' } }] });
    await openTasks(user);
    const cards = await within(await screen.findByRole('region', { name: 'Work of the departments' })).findAllByRole('article');
    expect(cards[0]).toHaveAccessibleName('#12 Checkout API');
    expect(cards[0]).toHaveTextContent('Waiting for your answer');
    expect(cards[0]).not.toHaveTextContent('Which card brands?');
    await user.click(within(cards[0]!).getByRole('button', { name: 'Open task' }));
    await waitFor(() => expect(calls.some(call => call.path === '/api/tasks/t13')).toBe(true));
  });

  it.each([
    ['en', /^Tasks/, 'Work of the departments', '0 of 1 done', 'Related tasks: 0 of 1 done', 'Not started yet', 'Assignee: Bruno', 'Open task'],
    ['ru', /^Задачи/, 'Работа отделов', 'Готово 0 из 1', 'Сопутствующие задачи: 0 из 1 готово', 'Еще не начата', 'Исполнитель: Bruno', 'Открыть задачу'],
  ])('counts the progress of a goal in its related tasks and unfolds them as short rows, the next level not unfolded (%s)', async (lang, tasks, board, done, related, notStarted, assignee, open) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      const GRAND = { ...SUBTASK, id: 't15', number: 15, title: 'Card brands', parentId: 't13' };
      shell({ [`GET ${ALL}`]: [200, { tasks: [...TASKS, { ...SUBTASK, brief: 'Enter the card.' }, GRAND, PLANNED] }] });
      await user.click(await screen.findByRole('button', { name: tasks }));
      const work = await screen.findByRole('region', { name: board });
      const checkout = await within(work).findByRole('article', { name: '#12 Checkout API' });
      expect(within(checkout).getByRole('progressbar', { name: done })).toHaveAttribute('aria-valuemax', '1');
      expect(within(checkout).getByRole('progressbar', { name: done })).toHaveAttribute('aria-valuenow', '0');
      expect(within(work).queryByText(/%/)).not.toBeInTheDocument();
      expect(within(within(work).getByRole('article', { name: '#11 Cart page' })).queryByRole('progressbar')).not.toBeInTheDocument();
      await user.click(within(checkout).getByRole('button', { name: related }));
      const row = within(checkout).getByRole('listitem', { name: '#13 Card form' });
      expect(row).toHaveTextContent(notStarted);
      expect(row).toHaveTextContent(assignee);
      expect(row).not.toHaveTextContent('Enter the card.');
      expect(within(row).queryByRole('progressbar')).not.toBeInTheDocument();
      expect(within(row).queryByRole('button', { name: /Related tasks|Сопутствующие/ })).not.toBeInTheDocument();
      expect(within(row).getByRole('button', { name: open })).toBeInTheDocument();
      expect(within(checkout).queryByText('Card brands')).not.toBeInTheDocument();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('picks a department only where the work is grouped by department or by release, not on what is in progress', async () => {
    const user = userEvent.setup();
    shell({});
    await openTasks(user);
    await screen.findByRole('region', { name: 'Work of the departments' });
    expect(screen.queryByRole('combobox', { name: 'Department' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'By department' }));
    expect(screen.getByRole('combobox', { name: 'Department' })).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Turns and releases' }));
    expect(screen.getByRole('combobox', { name: 'Department' })).toBeInTheDocument();
  });

  it('folds what is done and cancelled at the bottom of what is in progress', async () => {
    const user = userEvent.setup();
    shell({});
    await openTasks(user);
    const work = await screen.findByRole('region', { name: 'Work of the departments' });
    const fold = await within(work).findByRole('button', { name: 'Done and cancelled: 1' });
    expect(within(work).queryByRole('article', { name: '#8 Login page' })).not.toBeInTheDocument();
    await user.click(fold);
    expect(within(work).getByRole('article', { name: '#8 Login page' })).toBeInTheDocument();
  });
});

describe('turns as releases', () => {
  const DONE_IN_TURN = { ...TASKS[1]!, id: 't16', number: 16, title: 'Price list', brief: '', status: 'done' as const, turn: 3, parentId: null };
  it.each([
    ['en', 'Tasks', 'Turns and releases', 'A turn is everything that goes into one release of the program.', 'Getting ready: turn 3, the release after v1.2.0', '1 of 5 goals done', 'Closed releases', 'Turn 2: release v1.2.0', 'tasks: 1', 'Open task'],
    ['ru', 'Задачи', 'Ходы и выпуски', 'Ход: все, что войдет в один выпуск программы.', 'Готовится: ход 3, выпуск после v1.2.0', 'Готово 1 из 5 целей', 'Закрытые выпуски', 'Ход 2: выпуск v1.2.0', 'задач: 1', 'Открыть задачу'],
  ])('gets the next release ready, counted in goals, and folds the closed releases with their tasks (%s)', async (lang, tasks, releases, why, preparing, goalsDone, closedHeading, released, count, open) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      const calls = shell({
        [`GET ${ALL}`]: [200, { tasks: [...TASKS, SUBTASK, PLANNED, DONE_IN_TURN, { ...CLOSED_TASKS[0]!, turn: 2 }] }],
        'GET /api/tasks/t9': [200, { task: { ...TASK_DETAIL, id: 't9', number: 9, title: 'Pick a payment provider', parentId: null } }],
      });
      await user.click(await screen.findByRole('button', { name: new RegExp(`^${tasks}`) }));
      await user.click(screen.getByRole('radio', { name: releases }));
      expect(await screen.findByText(new RegExp(`^${why}`))).toBeInTheDocument();
      const next = screen.getByRole('region', { name: preparing });
      expect(within(next).getByRole('progressbar', { name: goalsDone })).toHaveAttribute('aria-valuenow', '1');
      expect(within(next).getByRole('progressbar', { name: goalsDone })).toHaveAttribute('aria-valuemax', '5');
      expect(within(next).getByRole('button', { name: /Price list/ })).toBeInTheDocument();
      expect(within(next).getByRole('button', { name: /Pick a payment provider/ })).toBeInTheDocument();
      /* The line that waits for the person's answer opens its task like the lines with work under them; a line with neither
         opens from its title alone. */
      expect(within(within(next).getByRole('listitem', { name: '#16 Price list' })).queryByRole('button', { name: open })).not.toBeInTheDocument();
      const closed = screen.getByRole('region', { name: closedHeading });
      /* Every closed release starts folded to its line. */
      expect(within(closed).getAllByRole('button').map(fold => fold.getAttribute('aria-expanded'))).toEqual(['false']);
      expect(within(closed).queryAllByRole('listitem')).toHaveLength(0);
      expect(within(closed).queryByRole('button', { name: /Login page/ })).not.toBeInTheDocument();
      await user.click(within(within(next).getByRole('listitem', { name: '#9 Pick a payment provider' })).getByRole('button', { name: open }));
      await waitFor(() => expect(calls.some(call => call.path === '/api/tasks/t9')).toBe(true));
      await user.click(within(closed).getByRole('button', { name: new RegExp(`${released}.*${count}`) }));
      expect(await within(closed).findByRole('button', { name: /Login page/ })).toBeInTheDocument();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it.each([
    ['en', 'Turns and releases', 'Show', 'Outside releases', 'Releases', 'Getting ready: turn 3, the release after v1.2.0'],
    ['ru', 'Ходы и выпуски', 'Показать', 'Задачи вне выпуска', 'Выпуски', 'Готовится: ход 3, выпуск после v1.2.0'],
  ])('shows the work outside every release apart, on its own choice (%s)', async (lang, releases, show, outside, back, preparing) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      const sales = { ...PLANNED, id: 't17', number: 17, title: 'Spring mailing', department: { id: 'd3', name: 'Sales' } };
      shell({ [`GET ${ALL}`]: [200, { tasks: [...TASKS, sales] }] });
      await user.click(await screen.findByRole('button', { name: lang === 'en' ? /^Tasks/ : /^Задачи/ }));
      await user.click(screen.getByRole('radio', { name: releases }));
      const choice = await screen.findByRole('group', { name: show });
      expect(screen.getByRole('region', { name: preparing })).toBeInTheDocument();
      expect(screen.queryByRole('article', { name: '#17 Spring mailing' })).not.toBeInTheDocument();
      await user.click(within(choice).getByRole('radio', { name: outside }));
      expect(await screen.findByRole('article', { name: '#17 Spring mailing' })).toBeInTheDocument();
      expect(screen.queryByRole('region', { name: preparing })).not.toBeInTheDocument();
      await user.click(within(choice).getByRole('radio', { name: back }));
      expect(await screen.findByRole('region', { name: preparing })).toBeInTheDocument();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it.each([
    ['en', 'Tasks', 'Work of the departments', 'Waiting for your answer', 'Not started yet', 'Not in a release yet'],
    ['ru', 'Задачи', 'Работа отделов', 'Ждет вашего ответа', 'Еще не начата', 'Еще не в выпуске'],
  ])('says in plain words that a task waits for the answer of the person and that one has not started (%s)', async (lang, tasks, board, yours, notStarted, outside) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      shell({});
      await user.click(await screen.findByRole('button', { name: new RegExp(`^${tasks}`) }));
      const work = await screen.findByRole('region', { name: board });
      expect(await within(work).findByRole('article', { name: '#9 Pick a payment provider' })).toHaveTextContent(yours);
      const planned = within(work).getByRole('article', { name: '#14 Refund button' });
      expect(planned).toHaveTextContent(notStarted);
      expect(planned).toHaveTextContent(outside);
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it("lists every department's turns by turn and release, and only the picked department's when one is picked", async () => {
    const user = userEvent.setup();
    const launch = { ...TURN, id: 'u5', number: 5, title: 'Spring launch', goal: 'Tell people.', departmentId: 'd3', messages: [] };
    shell({ 'GET /api/turns': [200, { turns: [FINISHED_TURN, TURN, launch] }] });
    await openTasks(user);
    await user.click(screen.getByRole('radio', { name: 'Turns and releases' }));
    expect(await screen.findByText(/turn 5/)).toBeInTheDocument();
    expect(screen.getByText(/turn 3/)).toBeInTheDocument();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Department' }), 'Development');
    expect(screen.getByText(/turn 3/)).toBeInTheDocument();
    expect(screen.queryByText(/turn 5/)).not.toBeInTheDocument();
  });

  it('shows the version a turn came out as, and no way to pick how a turn runs, as each is the next release of its department', async () => {
    const user = userEvent.setup();
    shell({});
    await openTasks(user);
    await user.click(screen.getByRole('radio', { name: 'Turns and releases' }));
    await user.click(await screen.findByRole('button', { name: /Turn 2: release v1\.2\.0/ }));
    expect(await screen.findByRole('button', { name: /Login page/ })).toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'How the turn runs' })).not.toBeInTheDocument();
    expect(screen.queryByText(/How the turn runs/)).not.toBeInTheDocument();
  });

  it.each([
    ['en', 'Choose: Price page', 'Give to the head of the department: 1', 'Given to the head of the department: #20.'],
    ['ru', 'Выбрать: Price page', 'Отдать главе отдела: 1', 'Отдано главе отдела: #20.'],
  ])('gives the chosen items to the head of the department at once, with no mode to pick (%s)', async (lang, choose, give, given) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      const calls = shell({
        'GET /api/departments/d2/backlog': [200, { items: [{ id: 'i1', departmentId: 'd2', title: 'Price page', text: '', by: { id: 'p1', name: 'Ivan' }, at: '2026-10-30T08:00:00.000Z' }] }],
        'POST /api/departments/d2/backlog/schedule': [200, { tasks: [{ id: 't20', number: 20 }] }],
      });
      await user.click(await screen.findByRole('button', { name: lang === 'en' ? /^Tasks/ : /^Задачи/ }));
      await user.click(screen.getByRole('radio', { name: lang === 'en' ? 'Turns and releases' : 'Ходы и выпуски' }));
      await user.selectOptions(screen.getByRole('combobox', { name: lang === 'en' ? 'Department' : 'Отдел' }), lang === 'en' ? 'Development' : 'Разработка');
      await user.click(await screen.findByRole('checkbox', { name: choose }));
      expect(screen.queryByRole('combobox', { name: lang === 'en' ? 'How the next turn runs' : 'Как пойдет следующий ход' })).not.toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: give }));
      await waitFor(() => expect(calls.find(c => c.method === 'POST' && c.path.endsWith('/schedule'))?.body).toEqual({ ids: ['i1'] }));
      expect(await screen.findByText(given)).toBeInTheDocument();
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });
});

/* Cards Hornhoof keeps for the person: of a version marked in the code with no release recorded, of a turn that is over. */
describe('cards for the person', () => {
  const TAG = {
    id: 'c1', about: 'release_tag', taskId: TASKS[0]!.id, number: TASKS[0]!.number, kind: null, level: null, words: 'Server words.', at: '2026-11-14T10:00:00.000Z',
    turn: { number: 24, version: null }, tag: { version: 'v1.7.0', why: 'unrecorded' },
  };
  const STALE = { ...TAG, id: 'c3', tag: { version: 'v1.7.1', why: 'stale' } };
  const SUMMARY = { ...TAG, id: 'c2', about: 'turn_summary', turn: { number: 23, version: 'v1.6.0' }, tag: null, at: '2026-11-13T10:00:00.000Z' };

  it.each([
    ['en', 'A version was marked without a release', 'Version v1.7.0 was marked in the code, but its release was not recorded and approved beforehand. So the tasks of Turn 24 are not counted as released, and the turn stays open. The head of the department was told.',
      'Version v1.7.1 was marked in the code, but the full check or the approval its release relied on no longer holds.', 'Turn 23 is over', 'Turn 23 came out as version v1.6.0. What went into it is under “Turns and releases”.', 'Open task'],
    ['ru', 'Версия отмечена без записи выпуска', 'Версия v1.7.0 отмечена в коде, но ее выпуск не был записан и одобрен заранее. Поэтому задачи хода 24 не считаются выпущенными, и ход остается открытым. Глава отдела уже знает.',
      'Версия v1.7.1 отмечена в коде, но полная проверка или одобрение, на которых держался ее выпуск, больше не действуют.', 'Ход 23 закончен', 'Ход 23 вышел версией v1.6.0. Что в него вошло, видно в разделе «Ходы и выпуски».', 'Открыть задачу'],
  ])('shows a version marked without a release and a turn that is over in plain words, and opens the task (%s)', async (lang, tagTitle, tagWords, staleWords, summaryTitle, summaryWords, open) => {
    localStorage.setItem('hh-lang', lang);
    try {
      const user = userEvent.setup();
      const calls = shell({ 'GET /api/wait-cards': [200, { cards: [TAG, STALE, SUMMARY], next: null }] });
      await user.click(await screen.findByRole('button', { name: lang === 'en' ? /^Tasks/ : /^Задачи/ }));
      const [tag, stale] = await screen.findAllByRole('region', { name: tagTitle });
      expect(tag).toHaveTextContent(tagWords);
      expect(stale).toHaveTextContent(staleWords);
      expect(screen.getByRole('region', { name: summaryTitle })).toHaveTextContent(summaryWords);
      expect(screen.queryByText('Server words.')).not.toBeInTheDocument();
      await user.click(within(tag!).getByRole('button', { name: open }));
      await waitFor(() => expect(calls).toContainEqual(expect.objectContaining({ method: 'GET', path: `/api/tasks/${TASKS[0]!.id}` })));
    } finally {
      localStorage.removeItem('hh-lang');
    }
  });

  it('says the person saw a card, which then goes, and nothing waits for them any more', async () => {
    const user = userEvent.setup();
    let seen = false;
    const calls = shell({
      'GET /api/requests': [200, decisions([])],
      'GET /api/wait-cards': () => [200, { cards: seen ? [] : [TAG], next: null }],
      'POST /api/wait-cards/c1/ack': () => { seen = true; return [200, { ok: true }]; },
    });
    await openTasks(user);
    const card = await screen.findByRole('region', { name: 'A version was marked without a release' });
    expect(screen.queryByText('Nothing waits for you.')).not.toBeInTheDocument();
    await user.click(within(card).getByRole('button', { name: 'Got it' }));
    await waitFor(() => expect(calls).toContainEqual(expect.objectContaining({ method: 'POST', path: '/api/wait-cards/c1/ack' })));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'A version was marked without a release' })).not.toBeInTheDocument());
  });

  it("keeps the person's own cards out of sight while another person's decisions are shown", async () => {
    const user = userEvent.setup();
    shell({ 'GET /api/org': [200, counted({ p1: 1, p4: 1 })], 'GET /api/requests': [200, decisions([{ ...REQUESTS[0]!, ownerPersonId: 'p4' }, REQUESTS[1]!])], 'GET /api/wait-cards': [200, { cards: [TAG], next: null }] });
    await user.click(await screen.findByRole('button', { name: 'Dan: 1 decision waits' }));
    const waiting = await screen.findByRole('region', { name: 'Waiting for you' });
    expect(within(waiting).getByText('Decisions for Dan')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'A version was marked without a release' })).not.toBeInTheDocument();
    await user.click(within(waiting).getByRole('button', { name: "Show everyone's decisions" }));
    expect(await screen.findByRole('region', { name: 'A version was marked without a release' })).toBeInTheDocument();
  });
});
