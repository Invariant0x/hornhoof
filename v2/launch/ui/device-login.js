// The tab that starts a sign-in owns its short-lived status capability.
import {fetchWithDeadline} from '../workspace/request.ts';
const key = 'hornhoof.device-login';
const el = id => document.getElementById(id);
let job;
try { job = JSON.parse(sessionStorage.getItem(key)); } catch {}
let provider, labels, refresh, timer, action, step;
const pending = () => ['downloading','requesting','waiting','checking'].includes(step?.stage);
function remember(value) {
  job = value;
  try { if (job) sessionStorage.setItem(key,JSON.stringify(job)); else sessionStorage.removeItem(key); } catch {}
}
function display() {
  el('device-login').hidden = !provider;
  if (!provider) return;
  const active = job?.id === provider && pending();
  const busy = Boolean(action) || (active && ['requesting','downloading','checking'].includes(step?.stage));
  el('device-start').hidden = active || step?.stage === 'saved';
  el('device-start').disabled = Boolean(action);
  el('device-cancel').hidden = !active;
  const status = el('device-status');
  const nextText = labels[step?.stage] || labels.deviceHint || '';
  if (status.textContent !== nextText) status.textContent = nextText;
  status.classList.toggle('busy', busy);
  const waiting = active && step.stage === 'waiting';
  el('device-steps').hidden = !waiting;
  const codeEl = el('device-code');
  const nextCode = waiting ? step.code : '';
  if (codeEl.textContent !== nextCode) {
    codeEl.textContent = nextCode;
    el('copy-code').textContent = labels.copyCode;
  }
  const site = el('verification-site');
  if (waiting) {
    site.href = step.url;
    site.textContent = labels.visitSite + ' \u00b7 ' + new URL(step.url).hostname;
  } else { site.removeAttribute('href'); site.textContent = ''; }
}
async function cancelJob(id, session) {
  try {
    const r = await fetchWithDeadline('/api/device/'+id,{method:'DELETE',headers:{Authorization:'Bearer '+session}});
    if (!r.ok && r.status !== 403) throw Error();
    if (job?.id === id && job.session === session) { remember(null); step = null; clearTimeout(timer); }
    if (provider === id) refresh();
    return true;
  } catch {
    if (job?.id === id && job.session === session) step = {stage:'plansError'};
    return false;
  }
}
async function poll() {
  clearTimeout(timer);
  const current = job;
  if (!current || current.id !== provider) return;
  try {
    const r = await fetchWithDeadline('/api/device/'+current.id,{headers:{Authorization:'Bearer '+current.session}});
    if (current !== job || current.id !== provider) return;
    if (r.status === 403) { remember(null); step = {stage:'expired'}; display(); return; }
    if (!r.ok) throw Error();
    const next = await r.json();
    if (current !== job || current.id !== provider) return;
    step = next;
    if (!pending()) { remember(null); refresh(); }
  } catch {
    if (current !== job || current.id !== provider) return;
    step = {stage:'plansError'};
  }
  display();
  if (job === current && current.id === provider && !document.hidden) timer = setTimeout(poll,1500);
}
export function deviceLogin(id,text,reload) {
  labels=text;refresh=reload;
  if (provider!==id) {
    const prev = provider;
    const prevJob = job;
    const prevPending = pending();
    provider=id;step=null;clearTimeout(timer);
    if (prev && prevJob?.id===prev && prevPending) {
      cancelJob(prev, prevJob.session);
      remember(null);
    }
    if (id && job?.id===id) {step={stage:'requesting'};poll();}
  }
  display();
}
export async function startDevice() {
  if (!provider || action) return;
  if (job?.id === provider && pending()) return;
  const id = provider;
  step = {stage:'requesting'};
  action = true;
  display();
  try {
    const r = await fetchWithDeadline('/api/device/'+id,{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
    if (!r.ok) { if(id===provider) step={stage:r.status===409?'loginBusy':'plansError'}; return; }
    const {session} = await r.json();
    if (id !== provider) {
      await cancelJob(id, session);
      return;
    }
    remember({id,session});
    step = {stage:'downloading'};
    poll();
  } catch { if(id===provider) step={stage:'plansError'}; }
  finally { action=false; display(); }
}
async function cancelDevice() {
  const current=job;
  if (!current || current.id!==provider || !pending()) return;
  await cancelJob(current.id, current.session);
}
export function ownsDevice(id) {
  return Boolean(id) && job?.id === id && typeof job.session === 'string' && job.session.length > 0;
}
export async function cancelDeviceFor(id) {
  if (!ownsDevice(id)) return false;
  return cancelJob(job.id, job.session);
}
el('device-start').addEventListener('click', startDevice);
el('device-cancel').addEventListener('click', cancelDevice);
el('copy-code').addEventListener('click',async () => {
  if (!step?.code) return;
  try { await navigator.clipboard.writeText(step.code);el('copy-code').textContent=labels.copied; }
  catch {const range=document.createRange();range.selectNodeContents(el('device-code'));getSelection().removeAllRanges();getSelection().addRange(range);}
});
document.addEventListener('visibilitychange',()=>{clearTimeout(timer);if(!document.hidden)poll();});
