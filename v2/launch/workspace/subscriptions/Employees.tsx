import { useT } from '../../../../apps/web/src/i18n';
import { Edge } from '../../../../apps/web/src/ui/Edge';

export type Employee = { id: string; name: string; slot?: number; group?: string; role?: string; model?: string; effort?: string; busy?: boolean };

export default function Employees({ agents, onAgent }: { agents: Employee[] | null; onAgent: (id: string) => void }) {
  const t = useT();
  if (agents === null) return <p>{t.subs.noReading}</p>;
  if (agents.length === 0) return <p>{t.cards.noAgents}</p>;

  const groups = new Map<string, Employee[]>();
  for (const agent of agents) {
    const key = agent.group || t.running.company;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(agent);
  }

  return (
    <div className="emp">
      {[...groups.entries()].map(([name, members]) => (
        <ul key={name} className="emp-group" role="list" aria-label={name}>
          {members.map((agent, i) => {
            const slot = agent.slot ?? 0;
            const x = (slot % 10) / 9 * 100;
            const y = Math.floor(slot / 10) / 9 * 100;
            const meta = [agent.model, agent.effort].filter(Boolean).join(' · ');
            return (
              <li key={agent.id} className={i ? 'emp-cell cont' : 'emp-cell'}>
                <div className="emp-cap" aria-hidden="true">{i === 0 && <span>{name}</span>}</div>
                <Edge className="emp-tile" cut={8} accent={Boolean(agent.busy)}>
                  <span className="employee-face" aria-hidden="true" style={{ backgroundPosition: `${x}% ${y}%` }} />
                  <span className="emp-r1">
                    {agent.busy != null && <i className={agent.busy ? 'emp-dot busy' : 'emp-dot'} role="img" aria-label={agent.busy ? t.machines.working : t.running.free} />}
                    <b><bdi>{agent.name}</bdi>{agent.role && agent.role !== agent.name && <span className="employee-role">{agent.role}</span>}</b>
                  </span>
                  {meta && <span className="emp-r2"><bdi>{meta}</bdi></span>}
                  <button type="button" className="emp-open" aria-label={t.window.openAgent(agent.name)} onClick={() => onAgent(agent.id)} />
                </Edge>
              </li>
            );
          })}
        </ul>
      ))}
    </div>
  );
}
