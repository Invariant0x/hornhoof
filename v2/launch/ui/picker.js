import {companyAccess} from './company-access.js';
import workspaceRoutes from './workspace-routes.json' with {type:'json'};
import {showWorkspaceHeader} from './workspace-header.js';
import { enterWorkspace, leaveWorkspace } from './workspace.js';
import { connectionEditor } from './plans.js';
import { messages } from './messages.js';
import { initLanguages, placeLanguage } from './language-menu.js';
import { companyAddress } from './connection.js';
import { renderTemplates, renderCompany } from './company-templates.js';
import { initWorlds, renderWorlds } from './world-picker.js';
import { fetchWithDeadline } from '../workspace/request.ts';

const {packs, key} = setupPrefs;
const workspacePages = new Set(Object.values(workspaceRoutes));
const byId = id => document.getElementById(id);
const steps = ['connect', 'world', 'name', 'types', 'plans'];
const panels = [...steps, 'existing', 'scene'];
const draftKey = key + '.company-draft';
const nameField = byId('company-name');
const address = byId('address');
let draft;
try { draft = JSON.parse(sessionStorage.getItem(draftKey)); } catch {}
if (!draft || typeof draft !== 'object') draft = {};
let world = setupPrefs.available.find(p => p.id === draft.world)?.id || setupPrefs.world;
let language = initLanguages(setupPrefs.language, id => {
  language = id;
  address.setCustomValidity(''); nameField.setCustomValidity('');
  preferences(); render();
});
const access = companyAccess(() => messages[language], () => {
  if (!company && draft.started) keepDraft();
});
let guest = false, remote = false;
let company;
let ready = false;
let step = 'connect';
let error = '';
nameField.value = typeof draft.name === 'string' ? draft.name : '';

function validName(value) {
  const name = value.trim();
  return name.length > 0 && [...name].length <= 80 && !/\p{Cc}/u.test(name);
}

function keepDraft() {
  draft.name = nameField.value;
  draft.world = world;
  draft.shareName = access.shareName();
  try { sessionStorage.setItem(draftKey, JSON.stringify(draft)); } catch {}
}

function preferences() {
  try { localStorage.setItem(key, JSON.stringify({world,language})); } catch {}
}

function progress(labels) {
  const bar = byId('progress');
  const value = steps.indexOf(step) + 1;
  bar.hidden = !value || Boolean(company);
  if (!value) return;
  const text = labels.progress(value, steps.length);
  byId('step-count').textContent = text;
  bar.setAttribute('aria-label', labels.setup);
  bar.setAttribute('aria-valuenow', value);
  bar.setAttribute('aria-valuetext', text);
  [...bar.querySelector('.progress-track').children].forEach((part,i) => part.classList.toggle('passed',i < value));
}

function render() {
  const labels = messages[language];
  const pack = packs.find(p => p.id === world);
  const panel = ['signin','invite'].includes(step) ? 'existing' : step;
  document.documentElement.lang = language;
  document.documentElement.dataset.world = world;
  document.documentElement.dataset.surface = pack.surface || '';
  const inCompany = Boolean(company && workspacePages.has(step));
  for (const id of panels) byId(id + '-step').hidden = id !== panel || !ready || (id === 'plans' && inCompany);
  for (const el of document.querySelectorAll('[data-text]')) el.textContent = labels[el.dataset.text];
  byId('guest-entry').hidden = !guest;
  if (guest) access.guest();
  progress(labels);
  let title = guest ? labels[location.pathname.startsWith('/invite/') ? 'joinCompany' : 'signin'] : labels[step];
  let notice = labels[error] || '';
  if (step === 'world' && !renderWorlds(packs, world, language, labels)) notice = labels.empty;
  if (step === 'types') {
    draft.template = renderTemplates(pack,language,draft.template,labels);
  }
  if (panel === 'existing') byId('address-label').textContent = step === 'invite' ? labels.invitationLink : labels.companyAddress;
  byId('settings-pane').hidden=!inCompany || step!=='settings';
  byId('scene-step').hidden=!inCompany || !ready;
  placeLanguage(inCompany ? byId('settings-pane') : document.querySelector('.shell header'));
  showWorkspaceHeader(inCompany?company:null,labels);
  if (inCompany) {
    if (step === workspaceRoutes.settings) access.settings();
    title = company.name;
    const departments = renderCompany(pack,company,language);
    enterWorkspace({pack,company,language,labels,departments,page:step,remote,logout: access.logout,connectionEditor});
  } else leaveWorkspace();
  const slot = byId('setup-connection-slot');
  if (step === 'plans' && !company) {
    byId('finish').textContent = labels.startGame;
    connectionEditor.mount(slot, labels, {
      previous: draft.provider,
      changed: state => {
        byId('skip-plan').hidden = Boolean(state?.connected?.length);
      }
    });
  } else {
    connectionEditor.unmount(slot);
  }
  byId('heading').textContent = title;
  document.title = title + ' | Hornhoof';
  byId('notice').textContent = notice;
  byId('retry-row').hidden = error !== 'loadError';
  document.querySelector('main.shell').hidden = inCompany;
}

function navigate(focus = true) {
  if (!ready) return;
  const requested = location.hash.slice(1);
  if (guest) {step='guest';render();return;}
  const external = requested === 'signin' || requested === 'invite';
  if (company && !external) {
    world = company.world;
    step = workspacePages.has(requested) && !(remote && requested==='plans') ? requested : workspaceRoutes.map;
  } else if (external || requested === 'connect') step = requested;
  else if (!draft.started) step = 'connect';
  else if (['types','plans'].includes(requested) && (!validName(nameField.value) || !access.canContinue())) step = 'name';
  else if (requested === 'plans' && !draft.reviewedTemplate) step = 'types';
  else step = steps.includes(requested) ? requested : 'world';
  if (location.hash !== '#' + step) history.replaceState(null,'','#' + step);
  error = '';
  address.value = '';
  address.setCustomValidity('');
  nameField.setCustomValidity('');
  render();
  if (focus && step!=='scene' && step!==workspaceRoutes.tasks && !(company && step==='plans')) byId(step==='settings'?'settings-heading':'heading').focus();
}

function openCompany(value) {
  company = value;
  try { sessionStorage.removeItem(draftKey); } catch {}
  draft = {};
}

async function load() {
  try {
    const res = await fetchWithDeadline('/api/company');
    if (res.status === 401) {guest=true;ready=true;navigate(false);return;}
    if (!res.ok) throw new Error();
    const state = await res.json();
    remote = Boolean(state.remote);
    if (state.suggestedName && typeof draft.name !== 'string') nameField.value = state.suggestedName;
    if (state.company) openCompany(state.company);
    else {
      if (state.previous && !draft.started && setupPrefs.available.some(p=>p.id===state.previous.world)) {
        world = state.previous.world;
      }
      access.restore(draft.shareName);
    }
    ready = true;
    navigate(false);
  } catch { error = 'loadError'; render(); }
}

async function create(event) {
  event.preventDefault();
  if (company) return;
  const buttons = Array.from(event.currentTarget.elements);
  if (buttons.some(button => button.disabled)) return;
  for (const button of buttons) button.disabled = true;
  try {
    const res = await fetchWithDeadline('/api/company',{method:'POST',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({name:nameField.value.trim(),world,template:draft.template || undefined})});
    if (res.status === 409) { await load(); return; }
    if (!res.ok) throw new Error();
    openCompany((await res.json()).company);
    try {await access.finish();}
    catch (err) {history.replaceState(null,'','#settings');navigate();byId('share-status').textContent=messages[language][err.status===409?'addressConflict':'shareIncomplete'];return;}
    history.replaceState(null,'','#scene');
    navigate();
  } catch { error = 'createError'; render(); }
  finally { for (const button of buttons) button.disabled = false; }
}

byId('create').addEventListener('click', () => { draft.started = true; keepDraft(); });
initWorlds(packs, selected => {
  if (world !== selected) draft.reviewedTemplate = false;
  world = selected;
  preferences(); keepDraft(); render();
}, render);
nameField.addEventListener('input', () => { nameField.setCustomValidity(''); keepDraft(); });
byId('name-step').addEventListener('submit', async event => {
  event.preventDefault();
  const button = event.currentTarget.querySelector('button[type="submit"]');
  if (button.disabled) return;
  nameField.value = nameField.value.trim();
  const name = nameField.value;
  if (!validName(name)) {
    const labels = messages[language];
    nameField.setCustomValidity(name ? labels.invalidName : labels.blank);
    nameField.reportValidity();
    return;
  }
  button.disabled = true;
  try {
    if (!await access.check()) return;
    if (step !== 'name' || nameField.value !== name) return;
    keepDraft(); location.hash = 'types';
  } finally {
    button.disabled = false;
  }
});
byId('template-grid').addEventListener('change', event => {
  draft.template = event.target.value; draft.reviewedTemplate = false;
  keepDraft(); render();
});
byId('types-step').addEventListener('submit', event => {event.preventDefault(); draft.reviewedTemplate = true; keepDraft(); location.hash='plans';});
byId('connection-choices').addEventListener('change', event => {
  if (!company) { draft.provider = event.target.value; keepDraft(); }
});
byId('plan-entry').addEventListener('submit', create);
address.addEventListener('input', () => address.setCustomValidity(''));
byId('existing-step').addEventListener('submit', event => {
  event.preventDefault();
  const invite = step === 'invite';
  const url = companyAddress(address.value,invite);
  if (url) location.assign(url);
  else { address.setCustomValidity(messages[language][invite ? 'invalidInvite' : 'invalidAddress']); address.reportValidity(); }
});
window.addEventListener('hashchange', () => navigate());
byId('retry').addEventListener('click',load);
load();
