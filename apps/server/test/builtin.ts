import { eq } from 'drizzle-orm';
import type { Db } from '../src/db/client.js';
import { machines, people } from '../src/db/schema.js';
import { ownBuiltin } from '../src/modules/nodes/hub.js';

/* The built-in node of a test's server, which runs under no machine id unless the test gives it one. */
export const BUILTIN = ownBuiltin({ machineId: null });

/* What the keeper writes on a request the built-in node of the machine with this row sent over that machine's peer link:
   the machine, and that its own node sent it. The app believes it from the keeper alone: start it with TUNNEL_HOST
   'localhost'. */
export const overPeerLink = (row: string) => ({ 'x-hornhoof-via': row, 'x-hornhoof-node': '1' });

/* Another machine of the company, the CEO's, which keeps a copy of its data and so runs a built-in node of its own,
   known to that node by this network id; what its peer link writes on that node's requests. */
export async function otherMachine(db: Db, networkId: string): Promise<Record<string, string>> {
  const [ceo] = await db.select().from(people).where(eq(people.isOwner, true));
  const [row] = await db.insert(machines).values({ companyId: ceo!.companyId, personId: ceo!.id, machineKey: `net-${networkId.slice(0, 20)}`, hostname: `host-${networkId.slice(0, 8)}`, role: 'data', networkId }).returning();
  return overPeerLink(row!.id);
}
