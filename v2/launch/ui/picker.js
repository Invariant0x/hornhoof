const root = document.documentElement;
const grid = document.getElementById('world-grid');
const controls = document.querySelector('.languages');
const search = document.getElementById('search');
const notice = document.getElementById('notice');
const words = {
  en: {next:'Continue', back:'Back', goalTitle:'Set your goal', goalLabel:'What would you like your team to achieve?', save:'Save goal', saved:'Goal saved.', saving:'Saving…', loadError:'Could not load the goal. Return to the world picker and try again.', saveError:'Could not save the goal. Try again.', blank:'Enter a goal.', title:'Choose your world', search:'Find a world', empty:'No matching worlds.', error:'Could not save on this device.'},
  ru: {next:'Дальше', back:'Назад', goalTitle:'Поставь цель', goalLabel:'Чего ты хочешь достичь вместе с командой?', save:'Сохранить цель', saved:'Цель сохранена.', saving:'Сохранение…', loadError:'Не удалось загрузить цель. Вернись к выбору мира и попробуй еще раз.', saveError:'Не удалось сохранить цель. Попробуй еще раз.', blank:'Введи цель.', title:'Выбери свой мир', search:'Найти мир', empty:'Миры не найдены.', error:'Не удалось сохранить на этом устройстве.'}
};
const {packs, key} = setupPrefs;
let language = setupPrefs.language;
let current = setupPrefs.world;
const worldStep = document.getElementById('world-step');
const goalStep = document.getElementById('goal-step');
const field = document.getElementById('goal-text');
const saveGoal = document.getElementById('save-goal');
let loaded = false;
let loading = false;
let goalNotice = '';
const warmImages = new Map();
function warm(pack) {
  for (const url of pack.warm || []) {
    if (warmImages.has(url)) continue;
    const image = new Image();
    warmImages.set(url, image);
    image.src = url;
    image.decode().catch(() => {});
  }
}
function save() {
  try { localStorage.setItem(key, JSON.stringify({world:current, language})); }
  catch { notice.textContent = words[language].error; }
}
function filter() {
  const query = search.value.trim().toLocaleLowerCase(language);
  let count = 0;
  for (const card of grid.children) {
    card.hidden = !card.textContent.toLocaleLowerCase(language).includes(query);
    if (!card.hidden) count++;
  }
  if (!worldStep.hidden) notice.textContent = count ? '' : words[language].empty;
}
function translate() {
  root.lang = language;
  const labels = words[language];
  const title = worldStep.hidden ? labels.goalTitle : labels.title;
  document.title = title + ' | Hornhoof';
  document.getElementById('heading').textContent = title;
  document.getElementById('next').textContent = labels.next;
  document.getElementById('back').textContent = labels.back;
  document.getElementById('goal-label').textContent = labels.goalLabel;
  saveGoal.textContent = labels.save;
  field.setCustomValidity('');
  if (worldStep.hidden) notice.textContent = labels[goalNotice] || '';
  search.placeholder = words[language].search;
  search.setAttribute('aria-label', words[language].search);
  for (const button of controls.children) button.setAttribute('aria-pressed', String(button.value === language));
  for (const [i, pack] of packs.entries()) {
    grid.children[i].querySelector('.name').textContent = pack.name[language] || pack.name.en;
    grid.children[i].querySelector('.detail').textContent = pack.detail[language] || pack.detail.en;
  }
  filter();
}
async function showStep(focus) {
  worldStep.hidden = location.hash === '#goal';
  goalStep.hidden = !worldStep.hidden;
  translate();
  if (focus) document.getElementById('heading').focus();
  if (goalStep.hidden || loaded || loading) return;
  loading = true;
  field.disabled = saveGoal.disabled = true;
  try {
    const res = await fetch('/api/goal');
    if (!res.ok) throw new Error();
    field.value = (await res.json()).goal;
    loaded = true;
    goalNotice = '';
  } catch { goalNotice = 'loadError'; }
  finally {
    loading = false;
    field.disabled = saveGoal.disabled = !loaded;
    if (!goalStep.hidden) notice.textContent = words[language][goalNotice] || '';
  }
}
async function submitGoal(event) {
  event.preventDefault();
  if (!loaded || saveGoal.disabled) return;
  const goal = field.value.trim();
  if (!goal) { field.setCustomValidity(words[language].blank); field.reportValidity(); return; }
  field.readOnly = saveGoal.disabled = true;
  goalNotice = 'saving';
  notice.textContent = words[language].saving;
  try {
    const res = await fetch('/api/goal', {method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify({goal})});
    if (!res.ok) throw new Error();
    field.value = (await res.json()).goal;
    goalNotice = 'saved';
  } catch { goalNotice = 'saveError'; }
  finally {
    field.readOnly = saveGoal.disabled = false;
    if (!goalStep.hidden) notice.textContent = words[language][goalNotice];
  }
}
function start() {
  for (const [i, card] of Array.from(grid.children).entries()) {
    const input = card.querySelector('input');
    input.checked = input.value === current;
    card.addEventListener('pointerenter', () => warm(packs[i]), {once:true});
    card.addEventListener('focusin', () => warm(packs[i]), {once:true});
  }
  // Keep the first paint free of textures for worlds the person has not selected.
  if (packs.length <= 4) window.addEventListener('load', () => {
    const preload = () => packs.forEach(warm);
    if ('requestIdleCallback' in window) requestIdleCallback(preload);
    else setTimeout(preload, 0);
  }, {once:true});
  search.hidden = packs.length < 9;
  window.addEventListener('hashchange', () => showStep(true));
  goalStep.addEventListener('submit', submitGoal);
  field.addEventListener('input', () => { field.setCustomValidity(''); goalNotice = ''; notice.textContent = ''; });
  showStep(false);
  grid.addEventListener('change', event => { current = event.target.value; root.dataset.world = current; save(); });
  controls.addEventListener('click', event => {
    if (event.target.tagName !== 'BUTTON') return;
    language = event.target.value; translate(); save();
  });
  search.addEventListener('input', filter);
}
start();
