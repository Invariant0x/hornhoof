import { eq, inArray, isNotNull } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, departments, divisionLinks, divisionPipelines, divisions, divisionStages, pipelines, subscriptions, turns } from '../src/db/schema.js';
import { divisionLine } from '../src/modules/divisions/build.js';
import { companyView } from '../src/modules/tools/company.js';
import { as, invitePerson, setUpCompany, testApp } from './helpers.js';

/* A division made through build_structure (#2470): from a division template, each department as a new department is
   made, with its turn and its pipelines, the division's own pipeline over them and, with staff, the roles the template
   names and the project manager; and a department made in a division that is there (#2484). */

async function company() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const build = (payload: Record<string, unknown>, token = ceo) => app.inject({ method: 'POST', url: '/api/departments/build', payload, ...as(token) });
  return { app, db, ceo, build };
}

describe('a division from its template (#2484)', () => {
  it('makes marketing: content, video production and management in it, each with its turn and pipelines, and the campaign over them', async () => {
    const { db, build } = await company();
    const res = await build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    expect(res.statusCode, res.body).toBe(201);
    const [marketing] = await db.select().from(divisions);
    expect(marketing).toMatchObject({ name: 'Marketing', templateKey: 'marketing', removedAt: null });
    expect(res.json().divisions).toEqual([marketing!.id]);
    expect(res.json().created).toHaveLength(3);

    const inside = await db.select().from(departments).where(eq(departments.divisionId, marketing!.id));
    expect(inside.map(d => [d.name, d.templateKey]).sort()).toEqual([['Content', 'marketing'], ['Management', 'marketing'], ['Video production', 'video_production']]);
    const ids = inside.map(d => d.id);
    /* Each with the ready pipelines of its template; a turn only once it keeps a repository, as any department. */
    expect(new Set((await db.select().from(pipelines).where(inArray(pipelines.departmentId, ids))).map(p => p.departmentId)).size).toBe(3);
    expect(await db.select().from(turns).where(inArray(turns.departmentId, ids))).toEqual([]);

    const [campaign] = await db.select().from(divisionPipelines).where(eq(divisionPipelines.divisionId, marketing!.id));
    expect(campaign).toMatchObject({ name: 'Campaign', isDefault: true });
    const stages = await db.select().from(divisionStages).where(eq(divisionStages.pipelineId, campaign!.id));
    const byName = (name: string) => inside.find(d => d.name === name)!.id;
    expect(stages.sort((a, b) => a.position - b.position).map(s => [s.name, s.departmentId])).toEqual([
      ['Brief and goal', byName('Management')], ['Text', byName('Content')], ['Video', byName('Video production')], ['Publication', byName('Content')],
    ]);
    const stageName = new Map(stages.map(s => [s.id, s.name]));
    const links = (await db.select().from(divisionLinks).where(eq(divisionLinks.pipelineId, campaign!.id))).map(l => [stageName.get(l.fromStageId), stageName.get(l.toStageId), l.kind]);
    expect(links).toHaveLength(5);
    expect(links).toContainEqual(['Video', 'Text', 'return']);
    expect(links).toContainEqual(['Text', 'Publication', 'next']);
  });

  it('hires the roles the template names in each department, and one project manager of the division in none', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    const [marketing] = await db.select().from(divisions);
    const inside = await db.select().from(departments).where(eq(departments.divisionId, marketing!.id));
    const rolesIn = async (name: string) => (await db.select().from(agents).where(eq(agents.departmentId, inside.find(d => d.name === name)!.id))).map(a => a.roleKey).sort();
    expect([...new Set(await rolesIn('Management'))]).toEqual(['MKT-HEAD', 'MKT-PM']);
    expect((await rolesIn('Content')).every(role => ['MKT-HEAD', 'MKT-WRITE', 'MKT-EDIT', 'MKT-SOCIAL', 'MKT-SEO'].includes(role!))).toBe(true);
    expect(await rolesIn('Video production')).toContain('VID-HEAD');
    const managers = await db.select().from(agents).where(eq(agents.kind, 'manager'));
    expect(managers).toEqual([expect.objectContaining({ divisionId: marketing!.id, departmentId: null, roleKey: 'DIV-PRJ', name: 'Project manager' })]);
  });

  it('makes a division without people when not staffed, and a second one of a template only under its own name', async () => {
    const { db, build } = await company();
    expect((await build({ items: [{ division: { template: 'marketing' } }] })).statusCode).toBe(201);
    expect(await db.select().from(agents).where(isNotNull(agents.divisionId))).toEqual([]);
    const again = await build({ items: [{ division: { template: 'marketing' } }] });
    expect(again.statusCode).toBe(400);
    expect(again.json().error.message).toMatch(/There is a division named Marketing already\. Give the new one its own name, such as "Marketing Europe"/);
    expect((await build({ items: [{ division: { template: 'marketing', name: 'Marketing Europe' } }] })).statusCode).toBe(201);
    expect((await db.select().from(divisions)).map(d => d.name).sort()).toEqual(['Marketing', 'Marketing Europe']);
  });

  it('refuses a division template that is not there', async () => {
    const { build } = await company();
    const res = await build({ items: [{ division: { template: 'kitchen' } }] });
    expect(res.statusCode).toBe(400);
    expect(res.json().error.message).toBe('There is no division template kitchen. The templates are: marketing.');
  });

  it('makes a department of a template in a division that is there, and refuses a division that is not', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }] });
    const [marketing] = await db.select().from(divisions);
    const res = await build({ items: [{ template: 'sales', division: marketing!.id }] });
    expect(res.statusCode, res.body).toBe(201);
    const [sales] = await db.select().from(departments).where(eq(departments.templateKey, 'sales'));
    expect(sales!.divisionId).toBe(marketing!.id);
    const none = await build({ items: [{ template: 'support', division: '00000000-0000-4000-8000-0000000000d9' }] });
    expect(none.statusCode).toBe(400);
    expect(none.json().error.message).toBe('There is no division with id 00000000-0000-4000-8000-0000000000d9. Call company to see the current ids.');
  });

  it("is the CEO's to make, not a department owner's", async () => {
    const { app, build, ceo } = await company();
    await build({ items: [{ template: 'sales' }] });
    const [sales] = await app.ctx.db.select().from(departments);
    const dana = await invitePerson(app, ceo, { name: 'Dana', email: 'dana@acme.com', access: { departments: [sales!.id] } });
    expect((await build({ items: [{ division: { template: 'marketing' } }] }, dana)).statusCode).toBe(403);
  });

  it('shows the orchestrator in company each division with its departments and manager, the division templates and the hints to split', async () => {
    const { app, db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    const [marketing] = await db.select().from(divisions);
    const [manager] = await db.select().from(agents).where(eq(agents.kind, 'manager'));
    const view = await companyView(db, app.ctx.templates, marketing!.companyId);
    const inside = view.departments.filter(d => d.division === marketing!.id).map(d => d.id);
    expect(inside).toHaveLength(3);
    expect(view.divisions).toEqual([{ id: marketing!.id, name: 'Marketing', about: marketing!.about, template: 'marketing', departments: inside, manager: { id: manager!.id, name: manager!.name } }]);
    expect(view.divisionTemplates).toEqual([{ key: 'marketing', name: 'Marketing', description: app.ctx.templates.divisions.get('marketing')!.description.en, departments: ['Content', 'Video production', 'Management'] }]);
    expect(view.splitHints).toEqual([]);
  });

  it('hires the project manager to wait for a plan when no subscription serves the whole company', async () => {
    const { db, build } = await company();
    await db.update(subscriptions).set({ removedAt: new Date() });
    await build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    const [manager] = await db.select().from(agents).where(eq(agents.kind, 'manager'));
    expect(manager).toMatchObject({ roleKey: 'DIV-PRJ', subscriptionId: null, model: '' });
  });

  it('removes a department of a division with its stages, and keeps the rest of the pipeline', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }] });
    const [video] = await db.select().from(departments).where(eq(departments.name, 'Video production'));
    const res = await build({ items: [{ department: video!.id, remove: true }] });
    expect(res.statusCode, res.body).toBe(201);
    const stages = await db.select().from(divisionStages);
    expect(stages.map(s => s.name).sort()).toEqual(['Brief and goal', 'Publication', 'Text']);
    const links = await db.select().from(divisionLinks);
    const names = new Map(stages.map(s => [s.id, s.name]));
    expect(links.map(l => [names.get(l.fromStageId), names.get(l.toStageId), l.kind]).sort()).toEqual([['Brief and goal', 'Text', 'next'], ['Text', 'Publication', 'next']]);
  });
});

describe("the orchestrator's line about a division (#2484)", () => {
  it('says a division was made, joined, or went into another with its departments or without', () => {
    expect(divisionLine({ id: 'a', name: 'Marketing', made: true, departments: ['Content', 'Video production'] })).toBe('Marketing made of Content, Video production');
    expect(divisionLine({ id: 'a', name: 'Marketing', made: false, departments: ['Sales'] })).toBe('Marketing joined by Sales');
    expect(divisionLine({ id: 'a', name: 'Marketing', made: false, departments: ['Content'], gone: 'Marketing Europe' })).toBe('Marketing Europe went into Marketing with Content');
    expect(divisionLine({ id: 'a', name: 'Marketing', made: false, departments: [], gone: 'Marketing Europe' })).toBe('Marketing Europe went into Marketing');
  });
});
