import {fetchWithDeadline} from '../workspace/request.ts';

const byId = id => document.getElementById(id);
let id, text, refresh, abort, receipt, agents, busy, name, invoker;

function drawReview() {
  if (receipt) {
    byId('disconnect-open').hidden = true;
    byId('disconnect-target').textContent = name || '';
    byId('disconnect-list').textContent = agents.length
      ? text.disconnectAgents + ' · ' + agents.map(a => a.id === 'orchestrator' ? text.orchestrator : a.name).join(', ')
      : text.disconnectNone;
  } else {
    byId('disconnect-open').hidden = false;
  }
}

function begin() {
  const active = new AbortController();
  abort = active;
  busy = true;
  byId('disconnect-message').textContent = text.loadingPlans;
  return active;
}

function reset() {
  abort?.abort(); abort = undefined;
  receipt = null; agents = null; busy = false;
  byId('disconnect-message').textContent = '';
  byId('disconnect-error').textContent = '';
  byId('disconnect-open').disabled = false;
  byId('disconnect-cancel').disabled = false;
  byId('disconnect-confirm').disabled = false;
  const dlg = byId('disconnect-review');
  if (dlg.open) dlg.close();
  drawReview();
}

async function open() {
  if (busy || !id) return;
  invoker = document.activeElement;
  reset();
  byId('disconnect-open').disabled = true;
  const active = begin();
  try {
    const response = await fetchWithDeadline('/api/team/connections/' + id, {signal: active.signal});
    if (active.signal.aborted) return;
    if (!response.ok) throw new Error();
    const result = await response.json();
    if (active.signal.aborted) return;
    if (typeof result.confirmation !== 'string' || !result.confirmation || !Array.isArray(result.agents)) throw new Error();
    receipt = result.confirmation;
    agents = result.agents;
    byId('disconnect-message').textContent = '';
    drawReview();
    const dlg = byId('disconnect-review');
    if (!dlg.open) dlg.showModal();
    byId('disconnect-cancel').focus();
  } catch {
    if (active.signal.aborted) return;
    receipt = null; agents = null;
    byId('disconnect-message').textContent = text.disconnectFailed;
    drawReview();
  } finally {
    if (!active.signal.aborted) {
      busy = false;
      byId('disconnect-open').disabled = false;
    }
  }
}

async function confirm() {
  if (busy || !receipt || !id) return;
  byId('disconnect-cancel').disabled = true;
  byId('disconnect-confirm').disabled = true;
  const active = begin();
  try {
    const response = await fetchWithDeadline('/api/team/connections/' + id, {
      method: 'DELETE', signal: active.signal,
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({confirmation: receipt})
    });
    if (active.signal.aborted) return;
    if (response.status === 409) {
      reset();
      byId('disconnect-message').textContent = text.disconnectChanged;
      if (invoker) { invoker.focus(); invoker = null; }
      else byId('disconnect-open').focus();
      return;
    }
    if (!response.ok) throw new Error();
    reset();
    refresh();
  } catch {
    if (active.signal.aborted) return;
    byId('disconnect-error').textContent = text.disconnectFailed;
    busy = false;
    byId('disconnect-cancel').disabled = false;
    byId('disconnect-confirm').disabled = false;
  }
}

function cancel() {
  if (busy) return;
  reset();
  if (invoker) { invoker.focus(); invoker = null; }
  else byId('disconnect-open').focus();
}

export function showDisconnect(newId, newText, newRefresh, newName) {
  text = newText; refresh = newRefresh; name = newName;
  if (newId !== id || !newId) reset();
  id = newId;
  byId('disconnect').hidden = !id;
  drawReview();
}

export function requestDisconnect(newId, newText, newRefresh, newName) {
  showDisconnect(newId, newText, newRefresh, newName);
  open();
}

byId('disconnect-open').addEventListener('click', () => {
  open();
});
byId('disconnect-cancel').addEventListener('click', cancel);
byId('disconnect-confirm').addEventListener('click', confirm);
byId('disconnect-review').addEventListener('cancel', e => {
  e.preventDefault();
  cancel();
});
