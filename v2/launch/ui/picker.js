import { messages } from './messages.js';
import { companyAddress } from './connection.js';
import { renderTemplates, describeTemplate, showCompanyTemplate } from './company-templates.js';
import { initWorlds, renderWorlds } from './world-picker.js';
import { renderScenarios, renderScene } from './scenes.js';

const {packs, key} = setupPrefs;
const byId = id => document.getElementById(id);
const steps = ['connect', 'world', 'name', 'types'];
const panels = [...steps, 'existing', 'scene'];
const draftKey = key + '.company-draft';
const nameField = byId('company-name');
const address = byId('address');
let draft;
try { draft = JSON.parse(sessionStorage.getItem(draftKey)); } catch {}
if (!draft || typeof draft !== 'object') draft = {};
let world = packs.find(p => p.id === draft.world)?.id || setupPrefs.world;
let language = setupPrefs.language;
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
  bar.hidden = !value;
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
  for (const button of byId('languages').children) button.setAttribute('aria-pressed',String(button.value === language));
  progress(labels);
  let title = labels[step];
  let notice = labels[error] || '';
  if (step === 'world' && !renderWorlds(packs, world, language, labels)) notice = labels.empty;
  if (step === 'types') {
    draft.template = renderTemplates(language, draft.template);
    describeTemplate(language, draft.template || '', labels.departments);
    byId('scenario-grid').setAttribute('aria-label',labels.startingScene);
    if (!pack.scenarios.some(s => s.id === draft.scenario)) draft.scenario = pack.scenarios[0].id;
    renderScenarios(pack, language, draft.scenario);
  }
  if (panel === 'existing') byId('address-label').textContent = step === 'invite' ? labels.invitationLink : labels.companyAddress;
  if (step === 'scene') {
    title = company.name;
    renderScene(pack, pack.scenarios.find(s => s.id === company.scenario), language);
    showCompanyTemplate(language, company.template, labels.departments);
  }
  byId('heading').textContent = title;
  document.title = title + ' | Hornhoof';
  byId('notice').textContent = notice;
  byId('retry-row').hidden = error !== 'loadError';
}

function navigate(focus = true) {
  if (!ready) return;
  const requested = location.hash.slice(1);
  const external = requested === 'signin' || requested === 'invite';
  if (company && !external) {
    world = company.world;
    step = 'scene';
  } else if (external || requested === 'connect') step = requested;
  else if (!draft.started) step = 'connect';
  else if (requested === 'types' && !nameField.value.trim()) step = 'name';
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
    if (state.company) openCompany(state.company);
    else if (state.previous && !draft.started) {
      world = state.previous.world;
      draft.scenario = state.previous.scenario;
    }
    ready = true;
    navigate(false);
  } catch { error = 'loadError'; render(); }
}

async function create(event) {
  event.preventDefault();
  const button = event.currentTarget.querySelector('button');
  if (button.disabled || company) return;
  button.disabled = true;
  try {
    const res = await fetch('/api/company',{method:'POST',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({name:nameField.value.trim(),world,scenario:draft.scenario,template:draft.template || undefined})});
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
  if (selected !== world) draft.scenario = '';
  world = selected;
  preferences(); keepDraft(); render();
}, render);
byId('languages').addEventListener('click', event => {
  if (event.target.tagName === 'BUTTON') {
    language = event.target.value; address.setCustomValidity(''); nameField.setCustomValidity('');
    preferences(); render();
  }
});
nameField.addEventListener('input', () => { nameField.setCustomValidity(''); keepDraft(); });
byId('name-step').addEventListener('submit', event => {
  event.preventDefault();
  nameField.value = nameField.value.trim();
  if (!nameField.value) { nameField.setCustomValidity(messages[language].blank); nameField.reportValidity(); return; }
  keepDraft(); location.hash = 'types';
});
byId('template-grid').addEventListener('change', event => {
  draft.template = event.target.value;
  describeTemplate(language, draft.template, messages[language].departments);
  keepDraft();
});
byId('scenario-grid').addEventListener('change', event => { draft.scenario = event.target.value; keepDraft(); });
byId('types-step').addEventListener('submit', create);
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
