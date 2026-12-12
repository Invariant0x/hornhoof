import { useT } from '../../../../apps/web/src/i18n';

function fnv1a(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

export default function Employees({ agents }: { agents: { id: string; name: string }[] | null }) {
  const t = useT();
  if (agents === null) return <p>{t.subs.noReading}</p>;
  if (agents.length === 0) return <p>{t.cards.noAgents}</p>;
  return (
    <ul className="account-employees">
      {agents.map(agent => {
        const slot = fnv1a(agent.id) % 100;
        const x = (slot % 10) / 9 * 100;
        const y = Math.floor(slot / 10) / 9 * 100;
        return (
          <li key={agent.id}>
            <span className="employee-face" aria-hidden="true" style={{ backgroundPosition: `${x}% ${y}%` }} />
            <bdi>{agent.name}</bdi>
          </li>
        );
      })}
    </ul>
  );
}
