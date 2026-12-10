const grid = document.getElementById('world-grid');
const search = document.getElementById('search');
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

export function initWorlds(packs, choose, onSearch) {
  for (const [i, card] of Array.from(grid.children).entries()) {
    card.addEventListener('pointerenter', () => warm(packs[i]), {once:true});
    card.addEventListener('focusin', () => warm(packs[i]), {once:true});
  }
  // Keep the first paint free of textures for worlds the person has not selected.
  if (packs.length <= 4) window.addEventListener('load', () => {
    const preload = () => { if (location.hash === '#world') packs.forEach(warm); };
    if ('requestIdleCallback' in window) requestIdleCallback(preload);
    else setTimeout(preload, 0);
  }, {once:true});
  search.hidden = packs.length < 9;
  grid.addEventListener('change', event => choose(event.target.value));
  search.addEventListener('input', onSearch);
}
export function renderWorlds(packs, current, language, labels) {
  search.placeholder = labels.search;
  search.setAttribute('aria-label', labels.search);
  const query = search.value.trim().toLocaleLowerCase(language);
  let count = 0;
  for (const [i, pack] of packs.entries()) {
    const card = grid.children[i];
    card.querySelector('input').checked = pack.id === current;
    card.querySelector('.name').textContent = pack.name[language] || pack.name.en;
    card.querySelector('.detail').textContent = pack.detail[language] || pack.detail.en;
    card.hidden = !card.textContent.toLocaleLowerCase(language).includes(query);
    if (!card.hidden) count++;
  }
  return count;
}
