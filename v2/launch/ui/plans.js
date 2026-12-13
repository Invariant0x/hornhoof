import {modelSetup} from './model-setup.js';
import {deviceLogin, startDevice, ownsDevice, cancelDeviceFor} from './device-login.js';
import {showChoices} from './choices.js';
import {connectionState, accountRows} from './plan-status.js';
import {fetchWithDeadline} from '../workspace/request.ts';
import {showDisconnect, requestDisconnect} from './disconnect.js';

const byId = id => document.getElementById(id);
let state, selected, timer, controller, labels, manage, lastSave;
let showing = false, failure = false, rechecking = false;
let createAbort, activeHost, group, changed;
let loginAbort;
const controls=byId('connection-controls');
const home=controls.parentNode;
const createButton=byId('new-connection').querySelector('button');
const createResult=byId('connection-result');

function stopLogin() {
  loginAbort?.abort(); loginAbort = undefined;
  byId('login-terminal-status').textContent = '';
  byId('login-terminal').hidden = true;
  byId('login-terminal-panel').hidden = true;
  byId('login-terminal-status').classList.remove('busy');
}

function connectionNotice(provider) {
  const {name, status} = provider;
  if (status === 'limited') {
    const limit = state.limits[provider.id];
    const reset = limit.resetsAt * 1000;
    const when = reset > Date.now() ? labels.limitReset(new Intl.DateTimeFormat(document.documentElement.lang,
      {dateStyle:'medium',timeStyle:'short'}).format(reset)) : reset ? labels.checkAfterReset : '';
    return [labels.limited(name,labels.limitWindows[limit.window]),when].filter(Boolean).join(' ');
  }
  if (status === 'restore') return labels.reopenForChat(name);
  if (status === 'signedIn') return labels.accountOnly(name);
  if (status === 'unreadable') return labels.unreadablePlan(name);
  if (status === 'pending') return labels.checkSaved;
  return '';
}

function planNotice(providers, current) {
  if (failure) return labels.plansError;
  if (!state) return labels.loadingPlans;
  if (current?.status === 'connecting') return labels.connecting;
  if (current?.status === 'limited') return connectionNotice(current);
  if (state.activity?.[selected]?.stage === 'failed') return labels.failedPlan;
  if (current) return connectionNotice(current);
  if (manage) return '';
  const issue = providers.find(p=>['unreadable','restore','limited'].includes(p.status));
  return issue ? connectionNotice(issue) : '';
}

function draw() {
  const connected = state?.connected || [];
  const providers = (state?.providers || []).map(provider => {
    const status = connectionState(provider,state);
    const base = provider.providerId ? (labels[provider.providerId] || provider.providerId) : labels[provider.id] || provider.name;
    const name = provider.providerId ? base + ' · ' + provider.name : base;
    return {...provider, name, status,
      detail:failure ? labels.connectionStates.unknown : labels.connectionStates[status]};
  });
  const current = providers.find(p=>p.id===selected);
  if (state) {
    showChoices(byId('plan-providers'),providers.filter(p => !p.custom),'plan-provider',selected);
    showChoices(byId('model-providers'),providers.filter(p => p.custom),'plan-provider',selected);
  }
  byId('subscriptions-title').hidden = group === 'api';
  byId('models-title').hidden = group === 'plan';
  byId('plan-providers').hidden = group === 'api';
  byId('model-providers').hidden = group === 'plan';
  const canAdd = manage && current && !failure && connected.includes(selected) && state?.activity?.[selected]?.stage !== 'connecting';
  byId('connection-add').hidden = !canAdd;
  if (canAdd) byId('connection-add').querySelector('summary').textContent = labels.addConnection + ' · ' + (labels[current.providerId] || current.providerId || current.name || selected);
  const pending = state?.pending?.includes(selected);
  const limited = state?.limits?.[selected];
  const attempt = state?.activity?.[selected];
  if (rechecking && attempt?.stage === 'saved' && attempt.at !== lastSave) rechecking = false;
  byId('plan-retry-row').hidden = !failure;
  const status = byId('plan-status');
  const method = !failure && state?.browserLogin && current?.method;
  const form = method==='model';
  const native = method==='device';
  const completed = !failure && manage && selected && connected.includes(selected) && attempt?.stage === 'saved' && attempt.at !== lastSave;
  const busy = !failure && (!state || attempt?.stage === 'connecting');
  const base = current?.providerId || selected;
  const terminalEnabled = method==='console' && state?.terminalLogin?.includes(base) && (!connected.includes(selected)||rechecking);
  byId('login-terminal-panel').hidden = !terminalEnabled;
  byId('login-terminal').hidden = !terminalEnabled || !loginAbort;
  byId('login-terminal-start').hidden = !terminalEnabled || Boolean(loginAbort);
  byId('login-terminal-cancel').hidden = manage || !loginAbort;
  status.classList.toggle('busy',busy && !native && !terminalEnabled);
  status.textContent = (native && attempt?.stage === 'connecting') ? '' : (terminalEnabled ? '' : planNotice(providers,current));

  modelSetup(form ? selected : null,labels,refresh,base);
  deviceLogin(native ? selected : null, labels, refresh);
  const box = byId('plan-instructions');
  box.hidden = form || native || terminalEnabled || !selected || !state || failure || (connected.includes(selected) && !rechecking && !limited);
  byId('copy-plan').hidden = box.hidden;
  byId('model-submit').hidden = !form;
  if (!native) byId('device-start').hidden = true;
  const saved = connected.includes(selected) || pending || state?.unreadable?.includes(selected);
  showDisconnect(manage && !failure && !busy && saved ? selected : null, labels, disconnected, current?.name);
  if (completed) { lastSave = attempt.at; box.hidden = true; byId('copy-plan').hidden = true; clearTimeout(timer); }
  changed?.(state, failure, selected, Boolean(completed));
  if (completed) return;
  if (box.hidden) return;
  const windows = (state.hostOS || (/Windows/i.test(navigator.userAgent) ? 'windows' : '')) === 'windows';
  const args = ['connect',location.port,selected,state.instance, ...(rechecking && !limited ? ['--sign-in-again'] : [])].join(' ');
  byId('plan-help').textContent = (pending || limited) ? labels.checkAgain : base === 'custom_api' ? labels.modelHelp :
    base === 'local_model' ? labels.localHelp : rechecking ? labels.reconnectPlan : labels.runPlan;
  byId('plan-command').textContent = windows
    ? '& ([scriptblock]::Create((Invoke-RestMethod https://hornhoof.org/v2/install.ps1))) ' + args
    : '(set -o pipefail; curl -fsSL https://hornhoof.org/v2/install.sh | bash -s -- ' + args + ')';
}

function disconnected() {
  selected = null;
  rechecking = false;
  draw();
  refresh();
}

async function refresh() {
  clearTimeout(timer); controller?.abort();
  const active = new AbortController(); controller = active;
  try {
    const response = await fetchWithDeadline('/api/plans',{signal:active.signal});
    if (!response.ok) throw new Error();
    const result = await response.json();
    if (active.signal.aborted) return;
    state = result; failure = false;
    if (!state.providers.some(p => p.id === selected)) selected = null;
  } catch { if (active.signal.aborted) return; failure = true; }
  if (!showing) return;
  draw();
  const hasConnecting = Object.values(state?.activity || {}).some(a => a.stage === 'connecting');
  if (!document.hidden && (!byId('plan-instructions').hidden || hasConnecting)) timer = setTimeout(refresh,2500);
}

function resetCreation() {
  createAbort?.abort(); createAbort = undefined;
  byId('connection-add').open = false; byId('connection-name').value = '';
  createResult.textContent = '';
  createButton.disabled = false;
}

export const connectionEditor = {
  accountRows,
  startDevice,
  startTerminal,
  remove(id, name) { requestDisconnect(id, labels, disconnected, name); },
  canCancelAttempt(id) {
    return ownsDevice(id) || (selected === id && Boolean(loginAbort));
  },
  async cancelAttempt(id) {
    if (state?.activity?.[id]?.stage !== 'connecting' || !connectionEditor.canCancelAttempt(id)) return false;
    try {
      if (selected === id && loginAbort) stopLogin();
      else if (!(await cancelDeviceFor(id))) return false;
      if (selected === id) connectionEditor.edit(group, undefined);
      await refresh();
      return true;
    } catch {
      return false;
    }
  },
  footer: byId('provider-actions'),
  mount(host, text, options) {
    if (activeHost === host) {
      labels = text; manage = Boolean(options.manage); changed = options.changed;
      draw();
      return;
    }
    activeHost = host; labels = text;
    manage = Boolean(options.manage); changed = options.changed;
    showing = true; state = null; failure = rechecking = false;
    selected = options.previous || null;
    group = manage ? 'all' : null;
    for (const id of ['plan-providers','model-providers']) byId(id).replaceChildren();
    controls.hidden = false;
    host.appendChild(controls);
    refresh();
  },
  unmount(host) {
    if (activeHost !== host) return;
    stopLogin();
    showDisconnect(null,labels,refresh);
    resetCreation();
    clearTimeout(timer); controller?.abort();
    showing = false; activeHost = undefined; changed = undefined; state = null;
    deviceLogin(null,labels,refresh); modelSetup(null,labels,refresh);
    controls.hidden = true;
    home?.appendChild(controls);
  },
  edit(newGroup, id) {
    const wasConnecting = Boolean(loginAbort) || ownsDevice(selected) || state?.activity?.[selected]?.stage === 'connecting';
    if (id !== selected || !id) stopLogin();
    group = newGroup;
    resetCreation();
    selected = id || null;
    rechecking = id ? (state?.connected?.includes(id) || false) : false;
    lastSave = id ? state?.activity?.[id]?.at : undefined;
    draw();
    if (manage && (id || wasConnecting)) refresh();
  }
};

byId('connection-choices').addEventListener('change', event => {
  stopLogin();
  resetCreation();
  selected = event.target.value; lastSave = state?.activity?.[selected]?.at; rechecking = state?.connected.includes(selected); byId('copy-plan').textContent = labels.copy; draw(); refresh();
});

async function startTerminal() {
  if (byId('login-terminal-panel').hidden || byId('login-terminal-start').hidden) return;
  if (loginAbort) { loginAbort.abort(); loginAbort = undefined; }
  const active = new AbortController(); loginAbort = active;
  const pinned = selected;
  byId('login-terminal').hidden = false;
  byId('login-terminal-start').hidden = true;
  byId('login-terminal-cancel').hidden = manage;
  byId('login-terminal-status').classList.add('busy');
  byId('login-terminal-status').textContent = labels.downloading;
  try {
    const module = await import('./runtime/window.js');
    if (active.signal.aborted) return;
    await module.mountLoginTerminal(pinned, active.signal, labels, () => { stopLogin(); refresh(); });
  } catch {
    if (active.signal.aborted) return;
    stopLogin();
    draw();
    byId('login-terminal-status').textContent = labels.authorization;
  }
}

byId('login-terminal-start').addEventListener('click', startTerminal);

byId('login-terminal-cancel').addEventListener('click', () => {
  stopLogin();
  draw();
});

byId('new-connection').addEventListener('submit', async event => {
  event.preventDefault();
  if (createAbort) return;
  const name = byId('connection-name').value.trim();
  if (!name) { createResult.textContent = labels.invalidConnection; return; }
  const provider = state?.providers?.find(p => p.id === selected);
  if (!provider) return;
  const base = provider.providerId || provider.id;
  createButton.disabled = true;
  createResult.textContent = labels.creatingConnection;
  const active = new AbortController(); createAbort = active;
  try {
    const response = await fetchWithDeadline('/api/connections', {
      method: 'POST', signal: active.signal,
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({provider: base, name})
    });
    if (active.signal.aborted) return;
    if (response.status === 409) { createResult.textContent = labels.duplicateConnection; return; }
    if (response.status === 400) { createResult.textContent = labels.invalidConnection; return; }
    if (!response.ok) { createResult.textContent = labels.storage; return; }
    const descriptor = await response.json();
    if (active.signal.aborted || !showing) return;
    if (!state.providers.some(p => p.id === descriptor.id)) state.providers.push(descriptor);
    selected = descriptor.id;
    rechecking = false;
    lastSave = undefined;
    resetCreation();
    draw();
    await refresh();
  } catch {
    if (active.signal.aborted) return;
    createResult.textContent = labels.storage;
  } finally {
    if (!active.signal.aborted) { createAbort = undefined; createButton.disabled = false; }
  }
});
byId('plan-retry').addEventListener('click',refresh);
byId('copy-plan').addEventListener('click', async () => {
  const code = byId('plan-command');
  try { await navigator.clipboard.writeText(code.textContent); byId('copy-plan').textContent = labels.copied; }
  catch {
    const range = document.createRange(); range.selectNodeContents(code);
    const selection = getSelection(); selection.removeAllRanges(); selection.addRange(range); code.focus();
  }
});

document.addEventListener('visibilitychange', () => {
  clearTimeout(timer);
  if (showing && !document.hidden) refresh();
});
