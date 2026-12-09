import { DEPARTMENT_TEMPLATES, type TemplateKey } from '@hornhoof/protocol';
import { and, eq, isNull, max, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { employeeChangedBy, type Person } from '../../auth/session.js';
import { agents, companies, departments, divisionLinks, divisionPipelines, divisions, divisionStages } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { modelOnPlan } from '../agents/role-model.js';
import { hireEmployee, hireManager, type Hired } from '../departments/hire.js';
import { planFor, rosterOf, templateTeams } from '../departments/roster.js';
import { deptName } from '../departments/templates.js';
import { linesToHire } from '../operations/ensure.js';
import { slotCapOfNew } from '../tasks/slots.js';
import type { Tx } from '../tasks/state.js';
import { ensureOpenTurn } from '../tasks/turn-department.js';
import type { DivisionPart } from '../tools/structure.js';
import { servingSubscriptions, spotIn, type HireLine } from '../tools/staff.js';
import { seedCatalogPipelines } from '../tracker/pipelines.js';
import type { DivisionTemplate } from '../templates/divisions.js';
import type { leaveCompany } from '../agents/routes.js';

export type Dept = typeof departments.$inferSelect;
export type Division = typeof divisions.$inferSelect;
export type Created = { id: string; template: TemplateKey | null; name: string | null; products: string[] };
export type Removed = { id: string; template: TemplateKey | null; name: string | null };
/* What a click did to a division, as the orchestrator reads it after: made, or joined by departments, or gone into another. */
export type DivisionNote = { id: string; name: string; made: boolean; departments: string[]; gone?: string };

/* One line of what a build did to a division, for the orchestrator's note: made, joined, or another one gone into it. */
export const divisionLine = (d: DivisionNote): string =>
  d.gone ? `${d.gone} went into ${d.name}${d.departments.length ? ` with ${d.departments.join(', ')}` : ''}` : `${d.name} ${d.made ? 'made of' : 'joined by'} ${d.departments.join(', ')}`;

/* The project manager's role of a division made without a template, by a move or a split. */
export const DEFAULT_MANAGER = 'DIV-PRJ';

/* One structure change as it is applied, in one transaction: who applies it, the place of the next department, and what it
   made, hired and left waiting for a plan, for the note after the click. */
export type Building = {
  ctx: Ctx;
  tx: Tx;
  me: Person;
  position: number;
  created: Created[];
  fresh: string[];
  hired: Hired[];
  waiting: string[];
  divisions: DivisionNote[];
  /* Managers a merge took out, with the jobs their leaving ended, for what follows once the build is in. */
  left: Left[];
};

export type Left = { agent: Pick<typeof agents.$inferSelect, 'id' | 'name' | 'companyId'>; ended: Awaited<ReturnType<typeof leaveCompany>> };

export async function startBuilding(ctx: Ctx, tx: Tx, me: Person): Promise<Building> {
  const [last] = await tx.select({ n: max(departments.position) }).from(departments).where(eq(departments.companyId, me.companyId));
  return { ctx, tx, me, position: (last?.n ?? -1) + 1, created: [], fresh: [], hired: [], waiting: [], divisions: [], left: [] };
}

const roleOf = (key: TemplateKey) => DEPARTMENT_TEMPLATES.find(t => t.key === key)!.roleCode;

/* People hired into a department by lines, those with no plan yet waiting for one. */
export async function hireLines(b: Building, dept: Dept, lines: HireLine[]): Promise<Hired[]> {
  const out: Hired[] = [];
  for (const line of lines) out.push(await hireEmployee(b.ctx, b.tx, { companyId: b.me.companyId, departmentId: dept.id }, line, employeeChangedBy(b.me)));
  b.waiting.push(...lines.filter(line => !line.subscription).map(line => line.name));
  return out;
}

export async function addProducts(b: Building, parent: Dept, names: string[]): Promise<Dept[]> {
  const made: Dept[] = [];
  for (const name of names) {
    const [row] = await b.tx.insert(departments).values({ companyId: b.me.companyId, name, parentId: parent.id, roleCode: parent.roleCode, position: b.position++ }).returning();
    made.push(row!);
  }
  return made;
}

/* A department made from a template, in a division or in none: its open turn and its ready pipelines come with it, and
   the products named. Its people come by staffDepartment. */
export async function newDepartment(b: Building, spec: { template: TemplateKey; name: string | null; note: string; divisionId: string | null; products?: string[] }): Promise<Dept> {
  const { tx, me } = b;
  const [dept] = await tx
    .insert(departments)
    .values({ companyId: me.companyId, templateKey: spec.template, name: spec.name, roleCode: roleOf(spec.template), about: spec.note, divisionId: spec.divisionId, position: b.position++, slotCap: slotCapOfNew(spec.template) })
    .returning();
  await tx.select(idOnly(companies)).from(companies).where(eq(companies.id, me.companyId)).for('no key update');
  await ensureOpenTurn(tx, me.companyId, dept!.id);
  await seedCatalogPipelines(b.ctx, tx, dept!, { personId: me.id });
  await addProducts(b, dept!, spec.products ?? []);
  b.created.push({ id: dept!.id, template: spec.template, name: dept!.name, products: spec.products ?? [] });
  b.fresh.push(dept!.id);
  return dept!;
}

/* The people of a department's template: its default roster and those who hold its pipelines' stages, and its teams as
   sub-units with their members; of the roles named only, when a division's template names some. */
export async function staffDepartment(b: Building, dept: Dept, roles: readonly string[] | null): Promise<void> {
  const within = { db: b.tx, templates: b.ctx.templates };
  const roster = (await rosterOf(within, b.me.companyId, dept)).filter(line => !roles || roles.includes(line.role));
  const { lines } = await linesToHire(b.ctx, b.tx, dept, roster, false);
  lines.push(...(await templateTeams(b.ctx, b.tx, dept, await servingSubscriptions(within, b.me.companyId, spotIn(dept)), roles)));
  b.hired.push(...(await hireLines(b, dept, lines)));
}

/* A new division, last in the company's order. */
export async function newDivision(b: Building, spec: { name: string; about: string; templateKey: string | null }): Promise<Division> {
  const [last] = await b.tx.select({ n: max(divisions.position) }).from(divisions).where(eq(divisions.companyId, b.me.companyId));
  const [division] = await b.tx.insert(divisions).values({ companyId: b.me.companyId, name: spec.name, about: spec.about, templateKey: spec.templateKey, position: (last?.n ?? -1) + 1 }).returning();
  return division!;
}

/* The division's live project manager, if it has one. */
export async function managerOf(tx: Tx, divisionId: string): Promise<typeof agents.$inferSelect | undefined> {
  const [manager] = await tx.select().from(agents).where(and(eq(agents.divisionId, divisionId), eq(agents.kind, 'manager'), isNull(agents.removedAt)));
  return manager;
}

/* Its project manager, in the role given, on the first plan that may serve the whole company and runs the role's tier, or
   waiting for one. A division keeps one. */
export async function hireDivisionManager(b: Building, division: Division, roleId: string): Promise<void> {
  const role = b.ctx.templates.managers.get(roleId)!;
  const plan = planFor(await servingSubscriptions({ db: b.tx }, b.me.companyId, { departmentId: null }), role);
  const line = { role: role.id, name: role.title.en, model: plan ? modelOnPlan(role.tier, plan) : '', subscription: plan?.id ?? null, skills: role.skills.filter(s => s.on).map(s => s.id) };
  b.hired.push(await hireManager(b.ctx, b.tx, { companyId: b.me.companyId, divisionId: division.id }, line, employeeChangedBy(b.me)));
  if (!line.subscription) b.waiting.push(line.name);
}

/* A pipeline of a division template made for the division, its stages on the departments made for it by key. */
async function addPipeline(b: Building, division: Division, made: ReadonlyMap<string, Dept>, p: DivisionTemplate['pipelines'][number], position: number): Promise<void> {
  const [pipeline] = await b.tx.insert(divisionPipelines).values({ companyId: b.me.companyId, divisionId: division.id, name: p.name, isDefault: p.isDefault, position }).returning();
  const stageIds = new Map<string, string>();
  for (const [i, s] of p.stages.entries()) {
    const [stage] = await b.tx.insert(divisionStages).values({ companyId: b.me.companyId, pipelineId: pipeline!.id, departmentId: made.get(s.department)!.id, name: s.name, position: i }).returning();
    stageIds.set(s.key, stage!.id);
  }
  if (!p.links.length) return;
  await b.tx.insert(divisionLinks).values(p.links.map(l => ({ companyId: b.me.companyId, pipelineId: pipeline!.id, fromStageId: stageIds.get(l.from)!, toStageId: stageIds.get(l.to)!, kind: l.kind })));
}

/* A division from its template: its departments, each made as a department is with its turn and pipelines, its pipelines
   over them, and with staff the people of each department, of the roles the template names, and its project manager. */
export async function buildDivision(b: Building, item: DivisionPart): Promise<Division> {
  const template = b.ctx.templates.divisions.get(item.division.template)!;
  const division = await newDivision(b, { name: item.division.name ?? template.title.en, about: item.note || template.description.en, templateKey: template.key });
  const made = new Map<string, Dept>();
  for (const d of template.departments) {
    const dept = await newDepartment(b, { template: d.template, name: d.name, note: '', divisionId: division.id });
    made.set(d.key, dept);
    if (item.staff) await staffDepartment(b, dept, d.roles);
  }
  for (const [i, p] of template.pipelines.entries()) await addPipeline(b, division, made, p, i);
  if (item.staff) await hireDivisionManager(b, division, template.manager);
  b.divisions.push({ id: division.id, name: division.name, made: true, departments: [...made.values()].map(deptName) });
  return division;
}

/* A division of the company that is still there. */
export async function liveDivision(db: Pick<Tx, 'select'>, companyId: string, id: string): Promise<Division | undefined> {
  const [division] = await db.select().from(divisions).where(and(eq(divisions.id, id), eq(divisions.companyId, companyId), isNull(divisions.removedAt)));
  return division;
}

/* A division made from a template is named after it, and a second one of the same name needs its own. */
export async function checkDivisionItem(db: Pick<Tx, 'select'>, companyId: string, templates: ReadonlyMap<string, DivisionTemplate>, item: DivisionPart): Promise<string | null> {
  const template = templates.get(item.division.template);
  if (!template) return `There is no division template ${item.division.template}. The templates are: ${[...templates.keys()].join(', ')}.`;
  const name = item.division.name ?? template.title.en;
  const [same] = await db.select(idOnly(divisions)).from(divisions)
    .where(and(eq(divisions.companyId, companyId), isNull(divisions.removedAt), sql`lower(${divisions.name}) = lower(${name})`));
  return same ? `There is a division named ${name} already. Give the new one its own name, such as "${name} Europe".` : null;
}
