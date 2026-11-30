import { eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { companies, machines, people } from '../src/db/schema.js';
import { pickBuiltin } from '../src/modules/nodes/builtin.js';
import { setUpCompany, testApp } from './helpers.js';

/* An API key travels in clear with each turn to the built-in node that takes it. A machine whose owner came to see less
   than the whole company keeps its node key, so its node still signs in: it takes no key's turn, whether the agent's
   program is there, or it is the only ready node besides a server's own that is down. Made-up machines and people. */
const OWN = 'a0'.repeat(16);
const DESK = 'b0'.repeat(16);

async function company(ready: string[]) {
  const { app, db } = await testApp({ HORNHOOF_MACHINE_ID: OWN });
  await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const [anna] = await db.insert(people).values({ companyId: acme!.id, name: 'Anna', email: 'anna@example.com', status: 'active', scopeKind: 'company' }).returning();
  await db.insert(machines).values({ companyId: acme!.id, personId: anna!.id, machineKey: 'anna-desk-key', hostname: 'anna-desk', role: 'data', networkId: DESK });
  vi.spyOn(app.ctx.hub, 'isReady').mockImplementation(id => id.kind === 'builtin' && ready.includes(id.machine));
  vi.spyOn(app.ctx.hub, 'builtins').mockImplementation(() => [...ready]);
  const sees = (scopeKind: 'company' | 'listed', status: 'active' | 'disabled' = 'active') => db.update(people).set({ scopeKind, status }).where(eq(people.id, anna!.id));
  return { ctx: app.ctx, db, sees };
}

describe('the built-in node an API key goes to', () => {
  it('stays on a machine whose owner sees the whole company, and leaves one whose owner came to see less', async () => {
    const c = await company([OWN, DESK]);
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(DESK);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(OWN);
    await c.sees('company', 'disabled');
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(OWN);
  });

  it("takes no other machine's node whose owner sees less while the server's own is down", async () => {
    const c = await company([DESK]);
    expect(await pickBuiltin(c.ctx, c.db, null)).toBe(DESK);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, null)).toBeNull();
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBeNull();
  });

  it("takes none of them as the machine of the agent's department either", async () => {
    const c = await company([OWN, DESK]);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, DESK, undefined, { machines: [DESK], stays: true })).toBe(OWN);
    expect(await pickBuiltin(c.ctx, c.db, null, undefined, { machines: [DESK], stays: false })).toBe(OWN);
  });
});
