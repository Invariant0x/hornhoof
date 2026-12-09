import { fileURLToPath } from 'node:url';
import { TEMPLATE_KEYS } from '@hornhoof/protocol';
import { describe, expect, it } from 'vitest';
import type { agents } from '../src/db/schema.js';
import { renderInstructions } from '../src/modules/agents/instructions.js';
import { CORE_SKILLS, HEAD_SKILLS, loadTemplates, MANAGER_SKILLS, MEMBER_SKILLS } from '../src/modules/templates/load.js';

/* A division's project manager (#2470): a role of its own, apart from every department's roster, with the skills to keep the
   division's plan, hand its work between departments and write one summary a day (#2475). */

const templates = loadTemplates(fileURLToPath(new URL('../../../templates', import.meta.url)));
const manager = templates.managers.get('DIV-PRJ')!;

type AgentRow = typeof agents.$inferSelect;

const pat = (over: Partial<AgentRow> = {}): AgentRow => ({
  id: '00000000-0000-4000-8000-000000000001', companyId: '00000000-0000-4000-8000-000000000002', kind: 'manager', name: 'Pat', originalName: null,
  model: 'opus', departmentId: null, divisionId: '00000000-0000-4000-8000-000000000003', teamId: null, subscriptionId: null, inboxMode: null, nodeId: null,
  builtinMachine: null, roleKey: 'DIV-PRJ', skills: manager.skills.filter(s => s.on).map(s => s.id), overrides: {}, templateHashes: {}, productId: null,
  createdBy: null, switchedOffAt: null, contextUsed: null, effort: null, timerMinutes: null, timerOrder: null, timerAt: null, timerForWork: false,
  timerNudgedAt: null, removedAt: null, createdAt: new Date(), ...over,
});

describe('the project manager role (#2475)', () => {
  it('is a role of a division, with a name in every language the templates have', () => {
    expect(manager).toMatchObject({ id: 'DIV-PRJ', kind: 'manager', title: { en: 'Project manager', ru: 'Менеджер проекта' } });
    expect(manager.body).toContain('division');
    expect(manager.body).toMatch(/^You are [^\n.!?]+\.$/);
  });

  it("is in no department's roster, and is not a product manager", () => {
    expect(templates.roles.has('DIV-PRJ')).toBe(false);
    for (const key of TEMPLATE_KEYS) expect(templates.roster(key).map(r => r.id)).not.toContain('DIV-PRJ');
    expect(manager.title.en).not.toMatch(/product/i);
  });

  it('locks on what every employee has and the plan, the hand-offs and the daily summary, and nothing of a head or a member', () => {
    const locked = manager.skills.filter(s => s.locked).map(s => s.id);
    expect(locked).toEqual(expect.arrayContaining([...CORE_SKILLS, ...MANAGER_SKILLS]));
    expect(MANAGER_SKILLS).toEqual(['hh-project-plan', 'hh-division-handoff', 'hh-daily-summary']);
    for (const id of [...HEAD_SKILLS, ...MEMBER_SKILLS]) expect(locked).not.toContain(id);
    for (const id of MANAGER_SKILLS) expect(templates.skills.get(id)?.title.ru).toBeTruthy();
  });

  it('wakes once a day for work to write the summary', () => {
    expect(manager.timer).toMatchObject({ minutes: 1440, forWork: true });
    expect(manager.timer!.order).toMatch(/summary/i);
  });

  it("tells a hired manager whose division it runs, with the manager's skills and its own words", () => {
    const told = renderInstructions(templates, pat(), { company: 'Acme', department: '', division: 'Marketing', product: null });
    expect(told.parts[0]!.text).toBe('You are Pat, the Project manager of the Marketing division at Acme.');
    expect(told.parts.some(p => p.kind === 'base' && p.text === manager.body)).toBe(true);
    const skills = told.parts.filter(p => p.kind === 'skill').map(p => p.id);
    expect(skills).toEqual(expect.arrayContaining([...MANAGER_SKILLS]));
    for (const id of [...HEAD_SKILLS, ...MEMBER_SKILLS]) expect(skills).not.toContain(id);
  });
});
