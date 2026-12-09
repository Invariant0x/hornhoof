import { eq, inArray } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, departments, divisionLinks, divisionPipelines, divisionStages, divisions } from '../src/db/schema.js';
import { company } from './department-owner-fixture.js';
import { as } from './helpers.js';

/* #2477: the company map reads the company's divisions from /api/org by the contract of #2470: each with its departments in
   the company's order, its project manager as an employee, and its pipelines with their stages and links; each department
   names its division. A removed division and an archived pipeline are gone. Made-up names. */
async function marketing() {
  const c = await company();
  const { db, companyId } = c;
  const [division] = await db.insert(divisions).values({ companyId, name: 'Marketing', about: 'Campaigns', templateKey: 'marketing', ownerPersonId: c.ids.sam, position: 1 }).returning();
  await db.insert(divisions).values({ companyId, name: 'Gone', removedAt: new Date() });
  await db.update(departments).set({ divisionId: division!.id }).where(inArray(departments.id, [c.dev.id, c.sales.id]));
  const [manager] = await db.insert(agents).values({ companyId, kind: 'manager', name: 'Mira', roleKey: 'DIV-PRJ', divisionId: division!.id, model: '' }).returning();
  const [campaign, old] = await db.insert(divisionPipelines).values([
    { companyId, divisionId: division!.id, name: 'Campaign', isDefault: true },
    { companyId, divisionId: division!.id, name: 'Old way', archivedAt: new Date() },
  ]).returning();
  const [brief, build, check] = await db.insert(divisionStages).values([
    { companyId, pipelineId: campaign!.id, departmentId: c.sales.id, name: 'Brief', position: 0 },
    { companyId, pipelineId: campaign!.id, departmentId: c.dev.id, name: 'Build', position: 1 },
    { companyId, pipelineId: campaign!.id, departmentId: c.sales.id, name: 'Check', position: 2 },
  ]).returning();
  const [oldStage] = await db.insert(divisionStages).values({ companyId, pipelineId: old!.id, departmentId: c.dev.id, name: 'Old', position: 0 }).returning();
  await db.insert(divisionLinks).values([
    { companyId, pipelineId: campaign!.id, fromStageId: brief!.id, toStageId: build!.id, kind: 'next' },
    { companyId, pipelineId: campaign!.id, fromStageId: build!.id, toStageId: check!.id, kind: 'next' },
    { companyId, pipelineId: campaign!.id, fromStageId: check!.id, toStageId: build!.id, kind: 'return' },
  ]);
  const org = async (token: string) => (await c.app.inject({ url: '/api/org', ...as(token) })).json();
  return { ...c, division: division!, manager: manager!, campaign: campaign!, stages: { brief: brief!, build: build!, check: check!, old: oldStage! }, org };
}

const byLink = (a: { from: string; to: string }, b: { from: string; to: string }) => `${a.from}${a.to}`.localeCompare(`${b.from}${b.to}`);

describe('the divisions of the company map (#2477)', () => {
  it('gives each division with its departments, its manager as an employee and its pipelines, and names the division on its departments', async () => {
    const f = await marketing();
    const org = await f.org(f.ceoToken);
    const [division, ...more] = org.divisions;
    expect(more).toEqual([]);
    expect(division).toMatchObject({
      id: f.division.id, name: 'Marketing', about: 'Campaigns', templateKey: 'marketing', ownerPersonId: f.ids.sam,
      managerAgentId: f.manager.id, manager: { id: f.manager.id, name: 'Mira', kind: 'manager', roleId: 'DIV-PRJ' },
      departmentIds: [f.dev.id, f.sales.id],
    });
    const { brief, build, check } = f.stages;
    expect(division.pipelines).toHaveLength(1);
    expect(division.pipelines[0]).toMatchObject({
      id: f.campaign.id, name: 'Campaign', isDefault: true,
      stages: [{ id: brief.id, departmentId: f.sales.id, name: 'Brief' }, { id: build.id, departmentId: f.dev.id, name: 'Build' }, { id: check.id, departmentId: f.sales.id, name: 'Check' }],
    });
    expect([...division.pipelines[0].links].sort(byLink)).toEqual([
      { from: brief.id, to: build.id, kind: 'next' },
      { from: build.id, to: check.id, kind: 'next' },
      { from: check.id, to: build.id, kind: 'return' },
    ].sort(byLink));
    const dept = (id: string) => org.departments.find((d: { id: string }) => d.id === id);
    expect([dept(f.dev.id).divisionId, dept(f.sales.id).divisionId]).toEqual([f.division.id, f.division.id]);
    /* The manager belongs to the division and to none of its departments. */
    expect(org.departments.flatMap((d: { employees: { id: string }[] }) => d.employees.map(e => e.id))).not.toContain(f.manager.id);
  });

  it('shows the divisions to a person of one department too, and a department in none stands at the top', async () => {
    const f = await marketing();
    await f.db.update(departments).set({ divisionId: null }).where(eq(departments.id, f.dev.id));
    const org = await f.org(f.samToken);
    expect(org.divisions.map((v: { id: string; departmentIds: string[] }) => [v.id, v.departmentIds])).toEqual([[f.division.id, [f.sales.id]]]);
    expect(org.departments.find((d: { id: string }) => d.id === f.dev.id).divisionId).toBeNull();
  });
});
