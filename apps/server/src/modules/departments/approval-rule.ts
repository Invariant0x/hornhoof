import { ruleOf, type ApprovalChannel } from '@hornhoof/protocol';
import { and, eq } from 'drizzle-orm';
import type { Db } from '../../db/client.js';
import { approvalPolicies, departments } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';

/* The rule a department keeps for a channel, read apart from the routes that change it, so the checks of a commit reach it
   without the release and task modules those routes use. */
export async function approvalRuleFor(db: Pick<Db, 'select'>, departmentId: string | null, channel: ApprovalChannel) {
  const [stored] = departmentId
    ? await db.select().from(approvalPolicies).where(and(eq(approvalPolicies.departmentId, departmentId), eq(approvalPolicies.channel, channel)))
    : [];
  return ruleOf(stored, channel);
}

/* Give approval checks and policy changes the same row to lock, including when the commit rule has no row yet. */
export function departmentPolicyRow(db: Pick<Db, 'select'>, departmentId: string) {
  return db.select(idOnly(departments)).from(departments).where(eq(departments.id, departmentId));
}
