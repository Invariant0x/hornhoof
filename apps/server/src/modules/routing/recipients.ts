import { and, asc, eq, isNull } from 'drizzle-orm';
import type { Db } from '../../db/client.js';
import { agents, departments } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { liveSubscription } from '../conversation/placement.js';

/* Who gets what goes along the company's lines (#2470), in one place: a task, what Hornhoof says of it, a letter that leaves
   its sender's department and what a department does not settle itself. A department's line runs from its head up to the
   project manager of its division, if it is in one, and on to the orchestrator; a division's own work starts at its manager.
   Letters are few, each to one recipient: the manager holds the division's plan and hears what a head could not settle and
   what a head writes up, never what Hornhoof says of a department's work or of an employee's machine. Operations' own
   watchers, and the people who decide, are chosen where they are. */

type Reader = { db: Pick<Db, 'select'> };
type Agent = typeof agents.$inferSelect;

/* Where work stands: a department (a product is in its department), or a division's own level, or neither. */
export type Place = { companyId: string; departmentId: string | null; divisionId?: string | null };

/* Whoever sends: an employee as it stands in the company. */
export type Sender = Pick<Agent, 'id' | 'kind' | 'companyId' | 'departmentId' | 'divisionId'>;

export type Ask =
  /* The one a task of the place goes to and who hears of it: its department's head, a division's manager for the division's
     own work, the orchestrator for work of no department and past a head who is not there. */
  | ({ kind: 'task' } & Place)
  /* The next one up from the sender on the line of the place: what its holder could not settle. */
  | ({ kind: 'escalation'; from: Sender } & Place)
  /* The one the sender writes to about what is outside its own department, and a project manager's daily summary: the next
     one up on its own line. */
  | { kind: 'letter'; from: Sender }
  /* Who hears what Hornhoof says of an employee's turn, program or machine: its head, and the orchestrator for a head or a
     manager. */
  | { kind: 'notice'; about: Sender };

/* live: only one whose plan is there to take a turn. except: ones it must not be, as the one who asks. */
export type Choice = { live?: (agentId: string) => Promise<boolean>; except?: readonly string[] };

/* One whose plan is still there to run its turn, for words that are no use to a plan that is gone. */
export const onPlan = (ctx: Reader) => async (agentId: string): Promise<boolean> => Boolean(await liveSubscription(ctx, agentId));

const active = and(isNull(agents.removedAt), isNull(agents.switchedOffAt));

/* The department a place is in, as the top of the company sees it: a product's department, and the division of that. */
async function topOf(ctx: Reader, departmentId: string): Promise<{ id: string; divisionId: string | null } | null> {
  const place = { id: departments.id, parentId: departments.parentId, divisionId: departments.divisionId };
  const [row] = await ctx.db.select(place).from(departments).where(eq(departments.id, departmentId));
  if (!row?.parentId) return row ? { id: row.id, divisionId: row.divisionId } : null;
  const [top] = await ctx.db.select(place).from(departments).where(eq(departments.id, row.parentId));
  return top ? { id: top.id, divisionId: top.divisionId } : null;
}

async function headOfTop(ctx: Reader, departmentId: string, evenOff: boolean): Promise<Agent | null> {
  const here = and(eq(agents.departmentId, departmentId), eq(agents.kind, 'head'), evenOff ? isNull(agents.removedAt) : active);
  const [head] = await ctx.db.select().from(agents).where(here).orderBy(asc(agents.createdAt)).limit(1);
  return head ?? null;
}

/* The head of a department, or of a product's department. evenOff: one switched off too, where the caller tells why it
   takes no work now. */
export async function departmentHead(ctx: Reader, departmentId: string, { evenOff = false } = {}): Promise<Agent | null> {
  const top = await topOf(ctx, departmentId);
  return top ? headOfTop(ctx, top.id, evenOff) : null;
}

/* The id of the head of a department, or null for work of no department or one with no head. */
export async function headIdOf(ctx: Reader, departmentId: string | null, how: { evenOff?: boolean } = {}): Promise<string | null> {
  return departmentId ? ((await departmentHead(ctx, departmentId, how))?.id ?? null) : null;
}

/* A department's stage results are its head's to take: no one else stands in for a head that is not there. */
export async function headOfTask(ctx: Reader, task: { departmentId: string | null }): Promise<string> {
  const head = task.departmentId ? await departmentHead(ctx, task.departmentId) : null;
  if (!head) throw new ApiError(409, 'conflict', 'The department needs a head to receive this stage result.', 'task_invalid');
  return head.id;
}

/* The project manager of a division. evenOff: one switched off too, where the caller tells why it takes no work now. */
export async function divisionManager(ctx: Reader, divisionId: string, { evenOff = false } = {}): Promise<Agent | null> {
  const here = and(eq(agents.divisionId, divisionId), eq(agents.kind, 'manager'), evenOff ? isNull(agents.removedAt) : active);
  const [manager] = await ctx.db.select().from(agents).where(here).limit(1);
  return manager ?? null;
}

async function orchestratorOf(ctx: Reader, companyId: string): Promise<Agent | null> {
  const [found] = await ctx.db.select().from(agents).where(and(eq(agents.companyId, companyId), eq(agents.kind, 'orchestrator'), active)).limit(1);
  return found ?? null;
}

/* The line of a place, from the bottom up, with nobody missing from it who is there now. withManager: the project manager of
   a department's division on it too; a division's own place always has its manager. */
async function lineOf(ctx: Reader, place: Place, withManager: boolean): Promise<Agent[]> {
  const top = place.departmentId ? await topOf(ctx, place.departmentId) : null;
  const divisionId = top ? (withManager ? top.divisionId : null) : (place.divisionId ?? null);
  const found = [top ? await headOfTop(ctx, top.id, false) : null, divisionId ? await divisionManager(ctx, divisionId) : null, await orchestratorOf(ctx, place.companyId)];
  return found.filter((agent): agent is Agent => agent !== null);
}

/* Where a task, or an employee, stands: a manager at its division's level, anyone else in its department. */
export const placeOf = (of: Place): Place => ({ companyId: of.companyId, departmentId: of.departmentId, divisionId: of.divisionId ?? null });

/* Who stands above the sender on a line: those after it, or the whole line for one who is not on it. */
function above(line: Agent[], from: Sender): Agent[] {
  const at = line.findIndex(agent => agent.id === from.id);
  return at < 0 ? line.filter(agent => agent.id !== from.id) : line.slice(at + 1);
}

/* The orchestrator asks the head of the place, or else the oldest head there is, as nobody stands above it. */
async function belowOrchestrator(ctx: Reader, place: Place, from: Sender): Promise<Agent[]> {
  const line = (await lineOf(ctx, place, true)).filter(agent => agent.id !== from.id);
  if (line.length) return line;
  return ctx.db.select().from(agents).where(and(eq(agents.companyId, place.companyId), eq(agents.kind, 'head'), active)).orderBy(asc(agents.createdAt)).limit(1);
}

async function candidates(ctx: Reader, ask: Ask): Promise<Agent[]> {
  switch (ask.kind) {
    case 'task':
      return lineOf(ctx, ask, false);
    case 'escalation':
      return ask.from.kind === 'orchestrator' ? belowOrchestrator(ctx, ask, ask.from) : above(await lineOf(ctx, ask, true), ask.from);
    case 'letter':
      /* An employee's letter goes up through its head, and past a head who is off to the orchestrator: only a head writes to
         the project manager. */
      return above(await lineOf(ctx, placeOf(ask.from), ask.from.kind === 'head'), ask.from);
    case 'notice':
      return above(await lineOf(ctx, { ...placeOf(ask.about), divisionId: null }, false), ask.about);
  }
}

/* The one to get it, or null where nobody can. */
export async function recipientFor(ctx: Reader, ask: Ask, choice: Choice = {}): Promise<Agent | null> {
  for (const agent of await candidates(ctx, ask)) {
    if (choice.except?.includes(agent.id)) continue;
    if (!choice.live || (await choice.live(agent.id))) return agent;
  }
  return null;
}

/* The id of the one recipientFor names, or null. */
export async function recipientIdFor(ctx: Reader, ask: Ask, choice: Choice = {}): Promise<string | null> {
  return (await recipientFor(ctx, ask, choice))?.id ?? null;
}

/* Whether one employee writes to another directly: within one department, a head to any head and the project manager of its
   division either way, and anyone to the orchestrator. Anyone else is reached through the one recipientFor names for a
   letter. */
export async function writesTo(ctx: Reader, me: Sender, target: Sender): Promise<boolean> {
  if (target.kind === 'orchestrator' || (me.kind === 'head' && target.kind === 'head')) return true;
  const [mine, theirs] = await Promise.all([topOfSender(ctx, me), topOfSender(ctx, target)]);
  if (mine && theirs) return mine.id === theirs.id;
  return runs(me, target, theirs) || runs(target, me, mine);
}

const topOfSender = (ctx: Reader, sender: Sender) => (sender.departmentId ? topOf(ctx, sender.departmentId) : null);

/* Whether a project manager runs the division a head's department is in. */
const runs = (manager: Sender, head: Sender, top: { divisionId: string | null } | null): boolean =>
  manager.kind === 'manager' && head.kind === 'head' && manager.divisionId !== null && top?.divisionId === manager.divisionId;
