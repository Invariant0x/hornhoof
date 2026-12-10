import {showChoices} from './choices.js';

const byId = id => document.getElementById(id);
let state, selected, timer, controller, labels, company;
let showing = false, failure = false, rechecking = false;

function draw() {
  const connected = state?.connected || [];
  if (state) showChoices(byId('plan-providers'),state.providers,'plan-provider',selected,labels.selected);
  byId('plan-retry-row').hidden = !failure;
  byId('finish').textContent = company ? labels.done : connected.length ? labels.finish : labels.skip;
  byId('plan-back').href = company ? '#scene' : '#types';
  byId('plan-status').textContent = failure ? labels.plansError : connected.length ?
    labels.connected(state.providers.filter(p => connected.includes(p.id)).map(p => p.name).join(', ')) : '';
  const box = byId('plan-instructions');
  box.hidden = !selected || !state || failure || (connected.includes(selected) && !rechecking);
  if (box.hidden) return;
  const windows = (state.hostOS || (/Windows/i.test(navigator.userAgent) ? 'windows' : '')) === 'windows';
  const args = ['connect',location.port,selected,state.instance, ...(rechecking ? ['--sign-in-again'] : [])].join(' ');
  byId('plan-help').textContent = rechecking ? labels.reconnectPlan : labels.runPlan;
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
  if (!document.hidden && !byId('plan-instructions').hidden && !state.connected.includes(selected)) timer = setTimeout(refresh,2500);
}

export function showPlans(visible, text, currentCompany, previous) {
  labels = text; company = currentCompany;
  if (!visible) {
    clearTimeout(timer); controller?.abort(); showing = false; return;
  }
  if (!showing) {
    showing = true; state = null; selected = previous || null; failure = rechecking = false;
    byId('plan-providers').replaceChildren();
    refresh();
  }
  draw();
}

byId('plan-providers').addEventListener('change', event => {
  selected = event.target.value; rechecking = state?.connected.includes(selected); byId('copy-plan').textContent = labels.copy; draw(); refresh();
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
