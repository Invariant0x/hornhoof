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
