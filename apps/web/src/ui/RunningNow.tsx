import { Fragment, type ReactNode } from 'react';
import { useLanguage, useT } from '../i18n';
import { useOpenAgent } from '../screens/AgentWindowContext';
import type { Me, Running, RunningAgent } from '../types';
import { Edge } from './Edge';
import { ProviderMark } from './icons';
import { ModelLine } from './ModelLine';
import { useNow } from './reset';
import { sayIf } from '@hornhoof/protocol';

export const workingCount = (agents: readonly RunningAgent[]) => agents.filter(a => a.busy).length;
export const agentAmounts = (agents: readonly RunningAgent[]) => [agents.length, workingCount(agents)];

export function AgentsCell({ agents }: { agents: RunningAgent[] }) {
  const t = useT();
  const busy = workingCount(agents);
  return <span><span className="num">{agents.length}</span>{busy > 0 && <>, <span className="tk">{t.running.working(busy)}</span></>}</span>;
}

const minutesSince = (since: string, now: number) => Math.floor(Math.max(0, now - Date.parse(since)) / 60_000);

/* What a busy employee is on, and for how long: its task, or the CEO it talks with, said to the CEO. */
function AgentTask({ agent: a, me, now }: { agent: RunningAgent; me: Me; now: number }) {
  const t = useT();
  if (!a.busy) return null;
  const on = a.task ? `#${a.task.number}` : a.withCeo && me.person.isOwner ? t.running.withYou : null;
  const parts = [on, a.since ? t.running.minutes(minutesSince(a.since, now)) : null].filter((part): part is string => Boolean(part));
  if (!parts.length) return null;
  return <span className="emp-task" title={a.task?.title}>{parts.map((part, i) => <Fragment key={i}>{i > 0 && ' · '}<bdi>{part}</bdi></Fragment>)}</span>;
}

/* An employee's tile: whether it works as the shape of its dot, its name and, on a machine's card, its program; its role
   and what it is on; its model. The whole tile opens the employee for whoever may. */
function AgentTile({ agent: a, me, now, mark }: { agent: RunningAgent; me: Me; now: number; mark: boolean }) {
  const openAgent = useOpenAgent();
  const t = useT();
  const { language } = useLanguage();
  const role = sayIf(a.title, language);
  return (
    <Edge className="emp-tile" cut={8} accent={a.busy}>
      <span className="emp-r1"><i className={a.busy ? 'emp-dot busy' : 'emp-dot'} role="img" aria-label={a.busy ? t.machines.working : t.running.free} /><b>{a.name}</b>{mark && <ProviderMark provider={a.provider} />}</span>
      <span className="emp-r2">{role && role !== a.name && <span>{role}</span>}<AgentTask agent={a} me={me} now={now} /></span>
      <span className="emp-r3"><ModelLine shown={a} /></span>
      {a.canOpen && <button type="button" className="emp-open" aria-label={t.window.openAgent(a.name)} onClick={() => openAgent(a.id)} />}
    </Edge>
  );
}

type Part = Running['parts'][number];

/* A part of a run the machine takes, in the same tile. */
function TestTile({ part: p, now }: { part: Part; now: number }) {
  const t = useT();
  return (
    <Edge className="emp-tile" cut={8} accent>
      <span className="emp-r1"><svg className="ic fl" viewBox="0 0 16 16" aria-hidden="true"><path d="M5 1h6M6 1v5l-4 7c-.5 1 .5 2 1 2h10c.5 0 1.5-1 1-2l-4-7V1M4.5 10h7" /></svg><b>{t.machines.part(p)}</b></span>
      <span className="emp-r2">{p.agent && <span>{t.running.startedBy(p.agent)}</span>}{p.startedAt && <span className="emp-task"><bdi>{t.running.minutes(minutesSince(p.startedAt, now))}</bdi></span>}</span>
      <span className="emp-r3" />
    </Edge>
  );
}

/* A department as a list named after it, its cells standing in the one grid: its name is written over its first cell, and
   the cells after it carry the line alone, so it goes on in the next row without its name. */
function Group({ name, cells }: { name: string; cells: [key: string, tile: ReactNode][] }) {
  return (
    <ul className="emp-group" role="list" aria-label={name}>
      {cells.map(([key, tile], i) => <li key={key} className={i ? 'emp-cell cont' : 'emp-cell'}><div className="emp-cap" aria-hidden="true">{i === 0 && <span>{name}</span>}</div>{tile}</li>)}
    </ul>
  );
}

function departmentGroups(agents: RunningAgent[], company: string) {
  const groups = new Map<string, { name: string; agents: RunningAgent[] }>();
  for (const agent of agents) {
    const key = agent.department?.id ?? '';
    if (!groups.has(key)) groups.set(key, { name: agent.department?.name ?? company, agents: [] });
    groups.get(key)!.agents.push(agent);
  }
  return [...groups.entries()].sort(([a], [b]) => Number(b === '') - Number(a === ''));
}

type Props = { agents: RunningAgent[]; parts?: Part[]; me: Me; marks?: boolean };

/* The employees on a machine or a plan as one grid of all departments, the company's first, then the others and their
   employees in the server's order, the parts of test runs last. */
export function RunningNow({ agents, parts = [], me, marks = false }: Props) {
  const t = useT();
  const now = useNow();
  const few = agents.length > 0 && agents.length <= 2 && !parts.length;
  return (
    <div className={few ? 'emp few' : 'emp'}>
      {departmentGroups(agents, t.running.company).map(([id, group]) => <Group key={id} name={group.name} cells={group.agents.map(a => [a.id, <AgentTile agent={a} me={me} now={now} mark={marks} />])} />)}
      {parts.length > 0 && <Group name={t.running.testGroup} cells={parts.map(p => [`${p.kind}-${p.run}-${p.part}`, <TestTile part={p} now={now} />])} />}
    </div>
  );
}
