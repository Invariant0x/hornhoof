import { eq, like } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { departments, tasks, turns } from '../src/db/schema.js';
import { answer, ask, cancel, loadTask } from '../src/modules/tasks/engine.js';
import { recordRelease, releaseRound } from '../src/modules/tasks/releases.js';
import type { Task } from '../src/modules/tasks/state.js';
import { turnDeadlineRound, type DeadlineView } from '../src/modules/tasks/turn-deadline.js';
import type { CiAt } from '../src/modules/testruns/github-ci.js';
import { company } from './department-owner-fixture.js';
import { BASE } from './development-echelons-fixture.js';
import { as, invitePerson, ownDatabases } from './helpers.js';
import { approvalCard, readyInTurn } from './turn-release-fixture.js';

ownDatabases();

/* #2437: a turn runs at most as long as its department lets it, 48 hours unless the people who run it set otherwise. Past that,
   Hornhoof gives the head of the department one task to release what was accepted into the turn, the way every release goes:
   the tag of that release closes the turn and opens the next at once, and what the release left out goes into it. Red CI
   releases nothing, and the turn says why. Time is the test's own clock; the repository and its CI are the test's own. */
const HOUR = 3_600_000;
const RUN = 'https://ci.example.test/acme/shop/runs/2437';
const RED: CiAt = { state: 'red', check: 'unit tests', url: RUN, outcome: 'failure' };

/* A department whose open turn holds a checked result accepted into it, or none yet, with the test's clock set to the time
   the turn opened. at says when, hours after it opened; clock sets the time there. */
async function turnOf(options: { accepted: boolean } = { accepted: true }) {
  const f = await readyInTurn();
  if (options.accepted) await f.accept();
  const opened = (await f.openTurn()).openedAt!;
  vi.useFakeTimers({ toFake: ['Date'], now: opened });
  onTestFinished(() => { vi.useRealTimers(); });
  const at = (hours: number) => new Date(opened.getTime() + hours * HOUR);
  const clock = (hours: number) => vi.setSystemTime(at(hours));
  const R = f.finalCommit;
  f.repo.between[`${BASE}..${R}`] = [{ sha: R, parents: [BASE] }];
  /* The tasks Hornhoof gave to release a turn by its deadline. */
  const given = () => f.db.select().from(tasks).where(like(tasks.title, 'Release Turn % by its deadline'));
  /* The deadline of a turn as Turns and releases shows it to the CEO. */
  const deadlineOf = async (turnId = f.turn.id): Promise<DeadlineView | null> => {
    const res = await f.app.inject({ method: 'GET', url: '/api/turns', ...as(f.ceoToken) });
    return (res.json().turns as { id: string; deadline: DeadlineView | null }[]).find(t => t.id === turnId)!.deadline;
  };
  /* The head records the release of R on the task, once the person approved its card. */
  const record = async (task: Task) => {
    const asked = await ask(f.ctx, f.head.id, task.id, await approvalCard(f.ctx, task, `Release turn ${f.turn.number}: main to ${R}.`, R));
    await answer(f.ctx, { personId: f.claude.ownerPersonId }, asked.request.id, { approve: true });
    return recordRelease(f.ctx, f.head.id, f.task.companyId, { task: task.number, commit: R });
  };
  return { ...f, at, clock, R, given, deadlineOf, record };
}

describe('a turn past its deadline (#2437)', () => {
  it('gives its head one task to release what was accepted, whose tag opens the next turn with what is left', async () => {
    const f = await turnOf();
    const going = (await f.create({ title: 'Still going' })).task;
    f.clock(47.9);
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toEqual([]);
    expect(await f.deadlineOf()).toMatchObject({ at: f.at(48).toISOString(), hours: 48, passed: false, task: null, ci: null });

    f.clock(48);
    await turnDeadlineRound(f.ctx);
    const [task, ...more] = await f.given();
    expect(more).toEqual([]);
    expect(task).toMatchObject({ assigneeAgentId: f.head.id, departmentId: f.task.departmentId, parentId: null, queuedAt: null, status: expect.not.stringMatching(/done|cancelled/) as unknown });
    /* What it says: the release as every release goes, a hotfix made outside the turn taken in first. */
    expect(task!.body).toContain(`take main into ${f.branch} first`);
    expect(task!.body).toContain('release_turn');
    expect(task!.body).toContain('green CI on that exact commit');
    /* A minute and an hour on: still that one task. */
    f.clock(48.02);
    await turnDeadlineRound(f.ctx);
    f.clock(49);
    await turnDeadlineRound(f.ctx);
    expect((await f.given()).map(t => t.id)).toEqual([task!.id]);
    expect((await f.openTurn()).deadlineTaskId).toBe(task!.id);
    expect(await f.deadlineOf()).toMatchObject({ passed: true, task: { id: task!.id, number: task!.number }, ci: { commit: f.R, state: 'green' } });

    /* The head records the release; a result accepted after it is not in it. */
    expect(await f.record(task!)).toMatchObject({ commit: f.R, tasks: [{ number: f.task.number }] });
    const [late] = await f.db.insert(tasks).values({ companyId: f.task.companyId, departmentId: f.task.departmentId, number: 9001, title: 'Accepted after the release', status: 'done', closedAt: new Date(), turnId: f.turn.id }).returning();
    f.repo.heads.main = f.R;
    f.repo.tags['v1.0.0'] = f.R;
    await releaseRound(f.ctx);

    expect((await f.db.select().from(turns).where(eq(turns.id, f.turn.id)))[0]).toMatchObject({ status: 'closed', version: 'v1.0.0', commit: f.R });
    /* The next turn opens at once, with nobody asked, and what the release left out goes into it; work still going joins
       the turn that is open when it is accepted. */
    const next = await f.openTurn();
    expect(next).toMatchObject({ number: f.turn.number + 1, baseVersion: 'v1.0.0', deadlineTaskId: null, openedAt: f.at(49) });
    expect((await loadTask(f.db, f.task.id)).turnId).toBe(f.turn.id);
    expect((await loadTask(f.db, late!.id)).turnId).toBe(next.id);
    expect(await loadTask(f.db, going.id)).toMatchObject({ turnId: null, status: expect.not.stringMatching(/done|cancelled/) as unknown });
    /* Its deadline counts from when it opened. */
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toHaveLength(1);
    expect(await f.deadlineOf(next.id)).toMatchObject({ at: f.at(97).toISOString(), passed: false, task: null });
  });

  it('gives a new task in place of one closed with no release some hours on, and none once a release of the turn is recorded', async () => {
    const f = await turnOf();
    const open = async () => (await f.given()).filter(t => t.status !== 'done' && t.status !== 'cancelled');
    f.clock(48);
    await turnDeadlineRound(f.ctx);
    const [first] = await open();
    /* The head lets it go while CI is red: the turn must not stand past its deadline with nobody asked to release it, nor
       be asked again every minute (#2437 Security): six hours on, a new task. */
    await cancel(f.ctx, { agentId: f.head.id }, first!.id, 'CI is red; the release waits for it.');
    for (const hours of [48 + 1 / 60, 48.5, 53.9]) {
      f.clock(hours);
      await turnDeadlineRound(f.ctx);
    }
    expect(await open()).toEqual([]);
    expect(await f.given()).toHaveLength(1);
    f.clock(54);
    await turnDeadlineRound(f.ctx);
    const [second, ...more] = await open();
    expect(more).toEqual([]);
    expect(second).toMatchObject({ assigneeAgentId: f.head.id, title: `Release Turn ${f.turn.number} by its deadline` });
    expect(second!.id).not.toBe(first!.id);
    expect((await f.openTurn()).deadlineTaskId).toBe(second!.id);
    /* The release recorded on it waits for its tag: closing the task meanwhile asks for no third. */
    await f.record(second!);
    await cancel(f.ctx, { agentId: f.head.id }, second!.id, 'Recorded; the tag follows.');
    f.clock(61);
    await turnDeadlineRound(f.ctx);
    expect(await open()).toEqual([]);
    expect(await f.given()).toHaveLength(2);
    expect((await f.openTurn()).deadlineTaskId).toBe(second!.id);
  });

  it('releases nothing while CI is red on the head of the turn branch, and the turn says why until it is green', async () => {
    const f = await turnOf();
    f.repo.ci = RED;
    f.clock(48);
    await turnDeadlineRound(f.ctx);
    const [task] = await f.given();
    const said = await f.deadlineOf();
    expect(said).toMatchObject({ passed: true, task: { number: task!.number }, ci: { commit: f.R, state: 'red', check: 'unit tests', url: RUN, at: f.at(48).toISOString() } });
    expect((said!.ci as { line: string }).line).toContain('red');
    /* A person of another department reads that CI is red and since when, not the commit, the check or its link, which name
       the repository: only the CEO's view and the people who run the department read where it is (#2437 Security). A person
       of this department reads it whole. */
    const [sales] = await f.db.insert(departments).values({ companyId: f.task.companyId, name: 'Sales', roleCode: 'SALES' }).returning();
    const pat = await invitePerson(f.app, f.ceoToken, { name: 'Pat', email: 'pat@example.test', access: { departments: [sales!.id], teams: [] } });
    const seenBy = async (token: string) => ((await f.app.inject({ method: 'GET', url: '/api/turns', ...as(token) })).json().turns as { id: string; deadline: DeadlineView | null }[]).find(t => t.id === f.turn.id)!.deadline;
    expect((await seenBy(pat))!.ci).toEqual({ state: 'red', at: f.at(48).toISOString() });
    const ola = await invitePerson(f.app, f.ceoToken, { name: 'Ola', email: 'ola@example.test', access: { departments: [f.task.departmentId!], teams: [] } });
    expect((await seenBy(ola))!.ci).toEqual(said!.ci);
    /* The release of R is refused on red CI, and the turn stays open. */
    await expect(f.record(task!)).rejects.toMatchObject({ status: 409, message: expect.stringContaining('red') as unknown });
    await releaseRound(f.ctx);
    expect(await f.openTurn()).toMatchObject({ id: f.turn.id, status: 'open' });

    /* CI is read again a few minutes on, not every minute. */
    f.repo.ci = undefined;
    f.clock(48 + 2 / 60);
    await turnDeadlineRound(f.ctx);
    expect((await f.deadlineOf())!.ci).toMatchObject({ state: 'red' });
    /* A read that fails keeps what was said before, and the next round reads again. */
    f.repo.ci = { state: 'unread', why: "the repository host didn't answer" };
    f.clock(48 + 6 / 60);
    await turnDeadlineRound(f.ctx);
    expect((await f.deadlineOf())!.ci).toMatchObject({ commit: f.R, state: 'red', at: f.at(48).toISOString() });
    f.repo.ci = undefined;
    f.clock(48 + 7 / 60);
    await turnDeadlineRound(f.ctx);
    expect((await f.deadlineOf())!.ci).toMatchObject({ commit: f.R, state: 'green', at: f.at(48 + 7 / 60).toISOString() });
    expect((await f.deadlineOf())!.ci).not.toHaveProperty('check');
    expect(await f.given()).toHaveLength(1);
  });

  it('gives no task while nothing was accepted into the turn, and one once a result is', async () => {
    const f = await turnOf({ accepted: false });
    f.clock(60);
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toEqual([]);
    expect(await f.deadlineOf()).toMatchObject({ passed: true, task: null, ci: null });
    await f.accept();
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toHaveLength(1);
  });

  it('runs as long as the people who run the department set, 12 to 336 hours, and 48 again once they unset it', async () => {
    const f = await turnOf();
    const put = (hours: unknown) => f.app.inject({ method: 'PUT', url: `/api/departments/${f.task.departmentId}/approval-policy/turn-hours`, payload: { hours }, ...as(f.ceoToken) });
    for (const wrong of [11, 337, 24.5, '24']) expect((await put(wrong)).statusCode).toBe(400);
    const set = await put(12);
    expect(set.statusCode).toBe(200);
    expect(set.json().turnHours).toEqual({ hours: 12, set: true, min: 12, max: 336 });
    f.clock(11.9);
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toEqual([]);
    f.clock(12);
    await turnDeadlineRound(f.ctx);
    expect(await f.given()).toHaveLength(1);
    expect(await f.deadlineOf()).toMatchObject({ at: f.at(12).toISOString(), hours: 12, passed: true });
    expect((await put(null)).json().turnHours).toEqual({ hours: 48, set: false, min: 12, max: 336 });
  });

  it('lets no person who does not run the department set how long its turn runs', async () => {
    const c = await company();
    const put = (departmentId: string) => c.app.inject({ method: 'PUT', url: `/api/departments/${departmentId}/approval-policy/turn-hours`, payload: { hours: 24 }, ...as(c.samToken) });
    const refused = await put(c.dev.id);
    expect(refused.statusCode).toBe(403);
    expect(refused.json().error.reason).toBe('policy_not_allowed');
    expect((await c.db.select({ hours: departments.turnMaxHours }).from(departments).where(eq(departments.id, c.dev.id)))[0]!.hours).toBeNull();
    /* Sam runs Sales: its own is his to set, though it keeps no repository and runs no turn yet. */
    const own = await put(c.sales.id);
    expect(own.statusCode).toBe(200);
    expect(own.json().turnHours).toBeNull();
    expect((await c.db.select({ hours: departments.turnMaxHours }).from(departments).where(eq(departments.id, c.sales.id)))[0]!.hours).toBe(24);
  });
});
