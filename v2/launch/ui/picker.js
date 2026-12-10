import { showPlans } from './plans.js';
import { messages } from './messages.js';
import { companyAddress } from './connection.js';
import { renderTemplates, renderCompany } from './company-templates.js';
import { initWorlds, renderWorlds } from './world-picker.js';

const {packs, key} = setupPrefs;
const byId = id => document.getElementById(id);
const steps = ['connect', 'world', 'name', 'types', 'plans'];
const panels = [...steps, 'existing', 'scene'];
const draftKey = key + '.company-draft';
const nameField = byId('company-name');
const address = byId('address');
let draft;
try { draft = JSON.parse(sessionStorage.getItem(draftKey)); } catch {}
if (!draft || typeof draft !== 'object') draft = {};
let world = packs.find(p => p.id === draft.world)?.id || setupPrefs.world;
const languageMenu = byId('languages');
let language = Array.from(languageMenu.options).some(o => o.value === setupPrefs.language) ? setupPrefs.language : languageMenu.value;
let company;
let ready = false;
let step = 'connect';
let error = '';
nameField.value = typeof draft.name === 'string' ? draft.name : '';

function keepDraft() {
  draft.name = nameField.value;
  draft.world = world;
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
  for (const id of panels) byId(id + '-step').hidden = id !== panel || !ready;
  for (const el of document.querySelectorAll('[data-text]')) el.textContent = labels[el.dataset.text];
  languageMenu.value=language;
  languageMenu.setAttribute('aria-label',labels.language);
  document.documentElement.dir=languageMenu.selectedOptions[0].dir;
  progress(labels);
  showPlans(step === 'plans', labels, company, draft.provider);
  let title = labels[step];
  let notice = labels[error] || '';
  if (step === 'world' && !renderWorlds(packs, world, language, labels)) notice = labels.empty;
  if (step === 'types') {
    draft.template = renderTemplates(pack,language,draft.template,labels);
  }
  if (panel === 'existing') byId('address-label').textContent = step === 'invite' ? labels.invitationLink : labels.companyAddress;
  if (step === 'scene') {
    title = company.name;
    renderCompany(pack,company,language,labels);
  }
  byId('heading').textContent = title;
  document.title = title + ' | Hornhoof';
  byId('notice').textContent = notice;
  byId('retry-row').hidden = error !== 'loadError';
  document.querySelector('main.shell').hidden = false;
}

function navigate(focus = true) {
  if (!ready) return;
  const requested = location.hash.slice(1);
  const external = requested === 'signin' || requested === 'invite';
  if (company && requested === 'plans') {world=company.world;step='plans';}
  else if (company && !external) {
    world = company.world;
    step = 'scene';
  } else if (external || requested === 'connect') step = requested;
  else if (!draft.started) step = 'connect';
  else if (['types','plans'].includes(requested) && !nameField.value.trim()) step = 'name';
  else if (requested === 'plans' && !draft.reviewedTemplate) step = 'types';
  else step = steps.includes(requested) ? requested : 'world';
  if (location.hash !== '#' + step) history.replaceState(null,'','#' + step);
  error = '';
  address.value = '';
  address.setCustomValidity('');
  nameField.setCustomValidity('');
  render();
  if (focus) byId('heading').focus();
}

function openCompany(value) {
  company = value;
  try { sessionStorage.removeItem(draftKey); } catch {}
}

async function load() {
  try {
    const res = await fetch('/api/company');
    if (!res.ok) throw new Error();
    const state = await res.json();
    if (state.suggestedName && typeof draft.name !== 'string') nameField.value = state.suggestedName;
    if (state.company) openCompany(state.company);
    else if (state.previous && !draft.started) {
      world = state.previous.world;
    }
    ready = true;
    navigate(false);
  } catch { error = 'loadError'; render(); }
}

async function create(event) {
  event.preventDefault();
  const button = event.currentTarget;
  if (company) {location.hash='scene';return;}
  if (button.disabled) return;
  button.disabled = true;
  try {
    const res = await fetch('/api/company',{method:'POST',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({name:nameField.value.trim(),world,template:draft.template || undefined})});
    if (res.status === 409) { await load(); return; }
    if (!res.ok) throw new Error();
    openCompany((await res.json()).company);
    history.replaceState(null,'','#scene');
    navigate();
  } catch { error = 'createError'; render(); }
  finally { button.disabled = false; }
}

byId('create').addEventListener('click', () => { draft.started = true; keepDraft(); });
initWorlds(packs, selected => {
  if (world !== selected) draft.reviewedTemplate = false;
  world = selected;
  preferences(); keepDraft(); render();
}, render);
languageMenu.addEventListener('change', () => {
  language = languageMenu.value;
  address.setCustomValidity(''); nameField.setCustomValidity('');
  preferences(); render();
});
nameField.addEventListener('input', () => { nameField.setCustomValidity(''); keepDraft(); });
byId('name-step').addEventListener('submit', event => {
  event.preventDefault();
  nameField.value = nameField.value.trim();
  if (!nameField.value) { nameField.setCustomValidity(messages[language].blank); nameField.reportValidity(); return; }
  keepDraft(); location.hash = 'types';
});
byId('template-grid').addEventListener('change', event => {
  draft.template = event.target.value; draft.reviewedTemplate = false;
  keepDraft(); render();
});
byId('types-step').addEventListener('submit', event => {event.preventDefault(); draft.reviewedTemplate = true; keepDraft(); location.hash='plans';});
byId('connection-choices').addEventListener('change', event => {
  if (!company) { draft.provider = event.target.value; keepDraft(); }
});
byId('finish').addEventListener('click', create);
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
