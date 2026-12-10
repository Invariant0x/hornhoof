import { messages } from './messages.js';
import { initWorlds, renderWorlds } from './world-picker.js';
import { renderScenarios, renderScene } from './scenes.js';

const {packs, key} = setupPrefs;
const root = document.documentElement;
const heading = document.getElementById('heading');
const field = document.getElementById('goal-text');
const goalForm = document.getElementById('goal-step');
const scenarioForm = document.getElementById('scenarios-step');
const notice = document.getElementById('notice');
const retry = document.getElementById('retry');
const controls = document.querySelector('.languages');
const steps = ['world', 'goal', 'scenarios', 'scene'];
let {language, world} = setupPrefs;
let step = 'world';
let choice = '';
let saved;
let loading;
let message = '';

async function record(name, value) {
  const options = value === undefined ? {} : {
    method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify(value)
  };
  const response = await fetch('/api/' + name, options);
  if (!response.ok) throw new Error('Project request failed');
  return response.json();
}

function load() {
  if (!loading) loading = Promise.all([record('goal'), record('start')]).then(([goal, start]) => {
    saved = {goal:goal.goal, start};
    field.value = saved.goal;
  }).finally(() => { loading = undefined; });
  return loading;
}

function preferences() {
  try { localStorage.setItem(key, JSON.stringify({world, language})); }
  catch { message = 'preferenceError'; }
}

function render() {
  const labels = messages[language];
  const pack = packs.find(item => item.id === world);
  root.lang = language;
  root.dataset.world = world;
  for (const id of steps) document.getElementById(id + '-step').hidden = id !== step;
  for (const el of document.querySelectorAll('[data-text]')) el.textContent = labels[el.dataset.text];
  for (const button of controls.children) button.setAttribute('aria-pressed', String(button.value === language));
  let title = labels[step];
  let status = labels[message] || '';
  if (step === 'world' && !renderWorlds(packs, world, language, labels)) status = labels.empty;
  if (step === 'scenarios') renderScenarios(pack, language, choice);
  if (step === 'scene') {
    const scene = pack.scenarios.find(s => s.id === saved.start.scenario);
    title = renderScene(pack, scene, language, saved.goal);
  }
  heading.textContent = title;
  document.title = title + ' | Hornhoof';
  notice.textContent = status;
  retry.hidden = message !== 'loadError';
}

async function navigate(focus = true) {
  const hash = location.hash;
  let next = hash.slice(1);
  message = '';
  if (next !== 'world') {
    try { if (!saved || next !== 'scenarios') await load(); }
    catch { if (location.hash === hash) { step = 'world'; message = 'loadError'; render(); } return; }
    if (location.hash !== hash) return;
    if (!next) next = saved.start.world ? 'scene' : 'world';
    if ((next === 'scene' || next === 'scenarios') && !saved.goal) next = 'goal';
    if (next === 'scene') {
      const pack = packs.find(p => p.id === saved.start.world);
      if (pack?.scenarios.some(s => s.id === saved.start.scenario)) world = pack.id;
      else { next = 'scenarios'; if (saved.start.world) message = 'invalidScene'; }
    }
    if (next === 'scenarios') {
      const pack = packs.find(p => p.id === world);
      choice = pack.scenarios.find(s => s.id === choice)?.id ||
        (saved.start.world === world && pack.scenarios.find(s => s.id === saved.start.scenario)?.id) || pack.scenarios[0].id;
    }
  }
  step = steps.includes(next) ? next : 'world';
  if (hash !== '#' + step) history.replaceState(null, '', '#' + step);
  field.setCustomValidity('');
  render();
  if (focus) heading.focus();
}

async function submit(event) {
  event.preventDefault();
  const form = event.currentTarget;
  const button = form.querySelector('button');
  if (button.disabled) return;
  const hash = location.hash;
  const editingGoal = form === goalForm;
  const value = editingGoal ? {goal:field.value.trim()} : {world, scenario:choice};
  if (editingGoal && !value.goal) { field.setCustomValidity(messages[language].blank); field.reportValidity(); return; }
  button.disabled = true;
  field.readOnly = true;
  scenarioForm.querySelector('fieldset').disabled = !editingGoal;
  try {
    const result = await record(editingGoal ? 'goal' : 'start', value);
    if (editingGoal) { saved.goal = field.value = result.goal; }
    else { saved.start = result; }
    if (location.hash === hash) location.hash = editingGoal ? 'scenarios' : 'scene';
  } catch { if (location.hash === hash) { message = 'saveError'; render(); } }
  finally { button.disabled = field.readOnly = scenarioForm.querySelector('fieldset').disabled = false; }
}

initWorlds(packs, selected => {
  world = selected; choice = ''; message = '';
  if (!location.hash) history.replaceState(null, '', '#world');
  preferences(); render();
}, render);
controls.addEventListener('click', event => {
  if (event.target.tagName === 'BUTTON') { language = event.target.value; preferences(); render(); }
});
goalForm.addEventListener('submit', submit);
scenarioForm.addEventListener('submit', submit);
scenarioForm.addEventListener('change', event => { choice = event.target.value; });
field.addEventListener('input', () => field.setCustomValidity(''));
retry.addEventListener('click', () => navigate());
window.addEventListener('hashchange', () => navigate());
render();
navigate(false);
