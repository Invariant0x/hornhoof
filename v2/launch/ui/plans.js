import {modelSetup} from './model-setup.js';
import {deviceLogin} from './device-login.js';
import {showChoices} from './choices.js';

const byId = id => document.getElementById(id);
let state, selected, timer, controller, labels, company, lastSave;
let showing = false, failure = false, rechecking = false;

function savedConnections(providers,connected,limits) {
  const ready = [], notices = [];
  for (const p of providers.filter(p => connected.includes(p.id))) {
    const limit = limits?.[p.id];
    if (!limit) {ready.push(p.name);continue;}
    const reset = limit.resetsAt * 1000;
    const when = reset > Date.now() ? labels.limitReset(new Intl.DateTimeFormat(document.documentElement.lang,
      {dateStyle:'medium',timeStyle:'short'}).format(reset)) : reset ? labels.checkAfterReset : '';
    notices.push([labels.limited(p.name,labels.limitWindows[limit.window]),when].filter(Boolean).join(' '));
  }
  if (ready.length) notices.unshift(labels.connected(ready.join(', ')));
  return notices.join(' ');
}
function draw() {
  const connected = state?.connected || [];
  const providers = (state?.providers || []).map(p => ({...p,name:labels[p.id] || p.name}));
  const isModel = p => p.id === 'custom_api' || p.id === 'local_model';
  if (state) {
    showChoices(byId('plan-providers'),providers.filter(p => !isModel(p)),'plan-provider',selected);
    showChoices(byId('model-providers'),providers.filter(isModel),'plan-provider',selected);
  }
  const pending = state?.pending?.includes(selected);
  const limited = state?.limits?.[selected];
  const attempt = state?.activity?.[selected];
  if (rechecking && attempt?.stage === 'saved' && attempt.at !== lastSave) rechecking = false;
  byId('plan-retry-row').hidden = !failure;
  byId('skip-plan').hidden = Boolean(company || connected.length);
  byId('plan-back').hidden = Boolean(company);
  const start = byId('finish');
  start.hidden = !company && !connected.length;
  start.textContent = company ? labels.openCompany : labels.startGame;
  const status = byId('plan-status');
  const busy = !failure && (!state || attempt?.stage === 'connecting');
  status.classList.toggle('busy',busy);
  status.textContent = failure ? labels.plansError : !state ? labels.loadingPlans :
    busy ? labels.connecting : pending ? labels.checkSaved : attempt?.stage === 'failed' ? labels.failedPlan :
    savedConnections(providers,connected,state?.limits);
  const form = state?.browserLogin && ['custom_api','local_model','glm'].includes(selected) && !failure;
  modelSetup(form ? selected : null,labels,refresh);
  const native = state?.browserLogin && ['codex','kimi'].includes(selected) && !failure;
  deviceLogin(native ? selected : null, labels, refresh);
  const box = byId('plan-instructions');
  box.hidden = form || native || !selected || !state || failure || (connected.includes(selected) && !rechecking && !limited);
  if (box.hidden) return;
  const windows = (state.hostOS || (/Windows/i.test(navigator.userAgent) ? 'windows' : '')) === 'windows';
  const args = ['connect',location.port,selected,state.instance, ...(rechecking && !limited ? ['--sign-in-again'] : [])].join(' ');
  byId('plan-help').textContent = (pending || limited) ? labels.checkAgain : selected === 'custom_api' ? labels.modelHelp :
    selected === 'local_model' ? labels.localHelp : rechecking ? labels.reconnectPlan : labels.runPlan;
  byId('plan-command').textContent = windows
    ? '& ([scriptblock]::Create((Invoke-RestMethod https://hornhoof.org/v2/install.ps1))) ' + args
    : '(set -o pipefail; curl -fsSL https://hornhoof.org/v2/install.sh | bash -s -- ' + args + ')';
}

async function refresh() {
  clearTimeout(timer); controller?.abort();
  const active = new AbortController(); controller = active;
  try {
    const response = await fetch('/api/plans',{signal:active.signal});
    if (!response.ok) throw new Error();
    const result = await response.json();
    if (active.signal.aborted) return;
    state = result; failure = false;
    if (!state.providers.some(p => p.id === selected)) selected = null;
  } catch { if (active.signal.aborted) return; failure = true; }
  if (!showing) return;
  draw();
  if (!document.hidden && !byId('plan-instructions').hidden) timer = setTimeout(refresh,2500);
}

export function showPlans(visible, text, currentCompany, previous) {
  labels = text; company = currentCompany;
  if (!visible) {
    clearTimeout(timer); controller?.abort(); showing = false; deviceLogin(null,labels,refresh); modelSetup(null,labels,refresh); return;
  }
  if (!showing) {
    showing = true; state = null; selected = previous || null; failure = rechecking = false;
    for (const id of ['plan-providers','model-providers']) byId(id).replaceChildren();
    refresh();
  }
  draw();
}

byId('connection-choices').addEventListener('change', event => {
  selected = event.target.value; lastSave = state?.activity?.[selected]?.at; rechecking = state?.connected.includes(selected); byId('copy-plan').textContent = labels.copy; draw(); refresh();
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
