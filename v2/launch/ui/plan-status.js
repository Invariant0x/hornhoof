export function connectionState({id, method}, state) {
  const stage = state.activity?.[id]?.stage;
  if (state.unreadable?.includes(id)) return 'unreadable';
  if (stage === 'connecting') return 'connecting';
  if (state.limits?.[id]) return 'limited';
  if (state.pending?.includes(id)) return 'pending';
  if (state.connected?.includes(id)) {
    if (state.ready?.includes(id)) return 'ready';
    return method === 'model' && state.ready ? 'restore' : 'signedIn';
  }
  return stage === 'failed' ? 'failed' : 'disconnected';
}

export function accountRows(state, assignments) {
  return (state.providers || []).reduce((rows, p) => {
    const status = connectionState(p, state);
    const named = p.providerId;
    const agents = assignments ? (assignments[p.id] || []) : null;
    if (status === 'disconnected' && !named && !agents?.length) return rows;
    rows.push({ id: p.id, providerId: named || p.id, name: p.name, status, agents, limit: state.limits?.[p.id], canAssign: status === 'ready' });
    return rows;
  }, []);
}
