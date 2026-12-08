import type { Department, Employee, Org, OrgDivision, PersonView } from '../src/types';
import { ME } from './api';

/* #2477: a company whose marketing grew into departments of its own, beside Development: a division of them with its project
   manager and its campaign, Management briefing Content, which hands to Video production, which sends it back. A responsible
   person runs a few of them. A map before divisions draws each as a department of the company. Made-up names and work. */
const STATUSES = ['working', 'idle', 'queued', 'waiting', 'handed', 'idle', 'working', 'off'] as const;
const uuid = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const FUNCTIONS = ['Content', 'Video production', 'Management', 'Social media', 'Events', 'Design', 'Public relations', 'Analytics', 'Partnerships', 'Localization'];
const functionName = (i: number) => FUNCTIONS[i] ?? `Function ${i + 1}`;
const AGENTS = 4;
/* How many departments each responsible person runs, the last one fewer: two of three, five of fifty. */
const runsOf = (count: number) => Math.max(2, Math.ceil(count / 10));

/* A department's head first, then its specialists. */
const RANKS = [
  { role: 'head', title: { en: 'Head', ru: 'Глава' }, kind: 'head' },
  { role: 'member', title: { en: 'Specialist', ru: 'Специалист' }, kind: 'worker' },
] as const;

const employee = (dept: number, i: number): Employee => {
  const rank = RANKS[Math.min(i, 1)]!;
  return {
    id: uuid(10_000 + dept * 10 + i), name: `Agent ${dept + 1}.${i + 1}`, roleId: `r${dept}-${rank.role}`, teamId: null, title: rank.title, kind: rank.kind,
    model: 'claude-opus-5-5', modelName: 'Opus 5.5', provider: 'claude', effort: null, state: 'working',
    status: STATUSES[(dept + i) % STATUSES.length]!, on: true, timer: null, task: null, context: 0.4, program: null, alarm: null, retry: null, failure: null, opens: true,
  };
};

type Person = PersonView & { deputy?: boolean; departments?: string[] };
const person = (n: number, name: string, departments: string[]): Person => ({
  id: `p${n}`, name, email: `p${n}@example.test`, title: 'Manager', status: 'active', isOwner: false,
  access: { whole: false, departments: departments.map(id => ({ id, name: id })), teams: [] }, pendingDecisions: 0,
  ...(departments.length > 1 ? { deputy: true, departments } : {}),
});
const CEO: Person = { id: 'p1', name: 'Owner', email: 'p1@example.test', title: 'CEO', status: 'active', isOwner: true, access: { whole: true, departments: [], teams: [] }, pendingDecisions: 0 };

function department(i: number, name: string, roleCode: string, people: PersonView[], ownerPersonId: string | null): Department {
  const employees = Array.from({ length: AGENTS }, (_, k) => employee(i, k));
  return {
    id: uuid(i + 1), name, templateKey: null, roleCode, about: '', agents: { total: AGENTS, working: employees.filter(e => e.status === 'working').length },
    products: [], teams: [], people, employees,
    roles: [
      { id: `r${i}-head`, title: { en: 'Head', ru: 'Глава' }, description: { en: '', ru: '' }, kind: 'head', gate: null },
      { id: `r${i}-member`, title: { en: 'Specialist', ru: 'Специалист' }, description: { en: '', ru: '' }, kind: 'member', gate: null },
    ],
    current: i % 2 ? { id: `t${i}`, number: 700 + i, title: `Work of ${name}` } : null,
    ownerPersonId,
  };
}

/* The marketing division over the functions, at least three, with its campaign among the first three of them. */
function marketing(ids: string[]): OrgDivision {
  const manager: Employee = { ...employee(90, 0), id: uuid(9_000), name: 'Mira', roleId: 'DIV-PRJ', title: { en: 'Project manager', ru: 'Менеджер проекта' }, kind: 'manager', status: 'working' };
  const [content, video, management] = ids as [string, string, string];
  const stage = (n: number, departmentId: string, name: string) => ({ id: uuid(9_100 + n), departmentId, name });
  const [brief, write, film] = [stage(0, management, 'Brief'), stage(1, content, 'Write'), stage(2, video, 'Film')];
  return {
    id: uuid(9_200), name: 'Marketing', about: 'Campaigns', templateKey: 'marketing', ownerPersonId: CEO.id, managerAgentId: manager.id, manager, departmentIds: ids,
    pipelines: [{
      id: uuid(9_300), name: 'Campaign', isDefault: true, stages: [brief, write, film],
      links: [{ from: brief.id, to: write.id, kind: 'next' }, { from: write.id, to: film.id, kind: 'next' }, { from: film.id, to: write.id, kind: 'return' }],
    }],
  };
}

/* Development and count marketing functions in the marketing division, with the people who run them: one who runs a single
   department stands beside it, one who runs several is a deputy over them. */
export function divisionsCompany(count: number): Org {
  const runs = runsOf(count);
  const ids = Array.from({ length: count }, (_, i) => uuid(i + 2));
  const runners = Array.from({ length: Math.ceil(count / runs) }, (_, k) => person(100 + k, `Runner ${k + 1}`, ids.slice(k * runs, (k + 1) * runs)));
  const own = (i: number) => runners[Math.floor(i / runs)]!;
  const division = marketing(ids);
  const functions = ids.map((_, i) => ({ ...department(i + 1, functionName(i), `M${i + 1}`, own(i).deputy ? [] : [own(i)], own(i).id), divisionId: division.id }));
  const departments = [department(0, 'Development', 'DEV', [], null), ...functions];
  return {
    company: ME.company,
    orchestrator: { id: 'a1', name: 'Orchestrator', model: 'claude-opus-5-5', effort: null, subscription: null, context: null, program: null, alarm: null, retry: null, failure: null },
    agents: { total: departments.length * AGENTS, working: departments.reduce((n, d) => n + d.agents.working, 0) },
    people: [CEO, ...runners.filter(p => p.deputy)],
    departments,
    divisions: [division],
  };
}
