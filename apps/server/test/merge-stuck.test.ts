import { sql } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { companies } from '../src/db/schema.js';
import { STUCK_MS, STUCK_TRIES, stuckMerges, stuckWords, tellOfStuckMerges } from '../src/modules/merge/stuck.js';
import { as, setUpCompany, testApp } from './helpers.js';

const CUT = 'The merge stopped: Connection terminated unexpectedly';

/* An app with a company, and merges that wait: one that failed often, one that waits long for its machine, one that
   just began, and one that is done. */
async function stand() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const now = new Date();
  const merge = (source: string, label: string, status: string, tries: number, error: string | null, ageMs: number) =>
    db.execute(sql`INSERT INTO net.merges (source, label, status, tries, error, created_at)
      VALUES (${source}, ${label}, ${status}, ${tries}, ${error}, ${new Date(now.getTime() - ageMs).toISOString()}::timestamptz)`);
  await merge('upload:hornhoof_upload_0123456789abcdef_20261125t101500', 'dev-mac\'s copy, uploaded on 25 Nov', 'pending', STUCK_TRIES + 92, CUT, 4 * 86_400_000);
  await merge('kept:hornhoof_before_t2', 'the database kept as hornhoof_before_t2', 'pending', 0, null, STUCK_MS + 60_000);
  await merge('kept:hornhoof_before_t3', 'the database kept as hornhoof_before_t3', 'pending', 1, 'Another session held a table the merge must lock, for longer than 10 s.', 60_000);
  await merge('kept:hornhoof_before_t1', 'the database kept as hornhoof_before_t1', 'done', STUCK_TRIES + 3, CUT, 5 * 86_400_000);
  return { app, db, ceo, acme: acme!, now };
}

describe('a merge that holds the prune of the journal', () => {
  it('is named with how often it was tried and what its last try said, and the CEO sees it on his screen', async () => {
    const s = await stand();
    const stuck = await stuckMerges(s.app.ctx, s.now);
    expect(stuck.map(({ label, tries, error }) => ({ label, tries, error }))).toEqual([
      { label: "dev-mac's copy, uploaded on 25 Nov", tries: STUCK_TRIES + 92, error: CUT },
      { label: 'the database kept as hornhoof_before_t2', tries: 0, error: null },
    ]);
    const res = await s.app.inject({ method: 'GET', url: '/api/requests', ...as(s.ceo) });
    expect(res.statusCode).toBe(200);
    expect(res.json().mergesStuck).toEqual(stuck);
  });

  it('tells the screens when one comes, once, and tells Operations which merge holds the prune and why, never to give it up', async () => {
    const s = await stand();
    const heard: string[] = [];
    s.app.ctx.bus.subscribe(s.acme.id, message => heard.push(message.type));
    await tellOfStuckMerges(s.app.ctx, s.now);
    await tellOfStuckMerges(s.app.ctx, s.now);
    expect(heard).toEqual(['requests']);
    const [first] = await stuckMerges(s.app.ctx, s.now);
    const words = stuckWords(first!);
    expect(words).toContain("dev-mac's copy, uploaded on 25 Nov");
    expect(words).toContain(first!.id);
    expect(words).toContain(CUT);
    expect(words).toContain('not pruned');
    expect(words).toContain('only the CEO decides');
    /* Once it went through, it is gone from the screens, which hear of that too. */
    await s.db.execute(sql`UPDATE net.merges SET status = 'merged' WHERE status = 'pending'`);
    await tellOfStuckMerges(s.app.ctx, s.now);
    expect(heard).toEqual(['requests', 'requests']);
    expect(await stuckMerges(s.app.ctx, s.now)).toEqual([]);
  });
});
