const root = document.documentElement;
const grid = document.getElementById('world-grid');
const controls = document.querySelector('.languages');
const search = document.getElementById('search');
const notice = document.getElementById('notice');
const words = {
  en: {title:'Choose your world', search:'Find a world', empty:'No matching worlds.', error:'Could not save on this device.'},
  ru: {title:'Выбери свой мир', search:'Найти мир', empty:'Миры не найдены.', error:'Не удалось сохранить на этом устройстве.'}
};
const {packs, key} = setupPrefs;
let language = setupPrefs.language;
let current = setupPrefs.world;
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
  notice.textContent = count ? '' : words[language].empty;
}
function translate() {
  root.lang = language;
  document.getElementById('heading').textContent = words[language].title;
  search.placeholder = words[language].search;
  search.setAttribute('aria-label', words[language].search);
  for (const button of controls.children) button.setAttribute('aria-pressed', String(button.value === language));
  for (const [i, pack] of packs.entries()) {
    grid.children[i].querySelector('.name').textContent = pack.name[language] || pack.name.en;
    grid.children[i].querySelector('.detail').textContent = pack.detail[language] || pack.detail.en;
  }
  filter();
}
function makeCard(pack) {
  const card = document.createElement('label');
  card.className = 'card';
  card.innerHTML = '<input type="radio" name="world"><img alt="" loading="lazy"><span class="caption"><span class="name"></span><span class="detail"></span></span>';
  const input = card.querySelector('input');
  input.value = pack.id;
  input.checked = pack.id === current;
  card.querySelector('img').src = '/worlds/' + pack.id + '/art/preview.jpg';
  card.addEventListener('pointerenter', () => warm(pack), {once:true});
  card.addEventListener('focusin', () => warm(pack), {once:true});
  return card;
}
function start() {
  grid.replaceChildren(...packs.map(makeCard));
  if (packs.length <= 4) requestAnimationFrame(() => packs.forEach(warm));
  search.hidden = packs.length < 9;
  translate();
  grid.addEventListener('change', event => { current = event.target.value; root.dataset.world = current; save(); });
  controls.addEventListener('click', event => {
    if (event.target.tagName !== 'BUTTON') return;
    language = event.target.value; translate(); save();
  });
  search.addEventListener('input', filter);
}
start();
