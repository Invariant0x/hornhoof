export function agentIdentity(
  agent: { id: string; name: string; department?: string },
  pack: { agentNames?: Record<string, string[]> },
  language: string
): { name: string; slot: number } {
  let h = 0x811c9dc5;
  for (let i = 0; i < agent.id.length; i++) {
    h ^= agent.id.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  const unsigned = h >>> 0;
  const slot = unsigned % 100;

  const isHead =
    agent.id === 'orchestrator' ||
    (!!agent.department && agent.id === 'head-' + agent.department);

  if (isHead) {
    const pool = pack.agentNames?.[language];
    if (pool && pool.length > 0) {
      return { name: pool[unsigned % pool.length], slot };
    }
  }

  return { name: agent.name, slot };
}
