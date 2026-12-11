import {prepareFlight} from './world-particles.js';

const grid = document.getElementById('world-grid');
const search = document.getElementById('search');

export function initWorlds(packs, choose, filter) {
  const warmed = new Set();
  function warm(event) {
    const id = event.target.closest('.card')?.querySelector('input').value;
    const pack = packs.find(p => p.id === id);
    if (!pack || pack.availability || warmed.has(id)) return;
    warmed.add(id);
    for (const url of pack.warm || []) { const img = new Image(); img.src = url; }
  }
  grid.addEventListener('pointerover', warm);
  grid.addEventListener('focusin', warm);
  let transition, flight;
  grid.addEventListener('change',event=>{
    if(event.target.disabled)return;
    const next=event.target.value, root=document.documentElement;
    transition?.skipTransition();
    transition=null;
    flight?.remove();flight=null;
    if (!document.startViewTransition || document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      delete root.dataset.leavingWorld;choose(next);return;
    }
    root.dataset.leavingWorld=root.dataset.world;
    const source=Array.from(grid.children).find(card=>card.querySelector('input').value===root.dataset.world);
    const destination=event.target.closest('.card');
    flight=prepareFlight(source,destination);
    const current=document.startViewTransition(()=>{
      if(transition!==current)return;
      choose(next);
      flight?.capture();
    });
    transition=current;
    current.ready.then(()=>{
      if(transition===current)flight?.play(Number(getComputedStyle(root).getPropertyValue('--world-ms')));
    },()=>{});
    const clear=()=>{
      if(transition!==current)return;
      flight?.remove();flight=null;transition=null;
      delete root.dataset.leavingWorld;
    };
    current.finished.then(clear,clear);
  });
  search.addEventListener('input', filter);
}

export function renderWorlds(packs, current, language, labels) {
  if (!grid.childElementCount) grid.append(document.getElementById('world-cards').content.cloneNode(true));
  search.hidden = packs.length < 9;
  search.placeholder = labels.search;
  search.setAttribute('aria-label', labels.search);
  const query = search.value.trim().toLocaleLowerCase(language);
  let count = 0;
  for (const [i, pack] of packs.entries()) {
    const card = grid.children[i];
    card.querySelector('input').checked = pack.id === current;
    const badge=card.querySelector('.coming-soon');if(badge)badge.textContent=labels.comingSoon;
    card.querySelector('.name').textContent = pack.name[language] || pack.name.en;
    card.querySelector('.detail').textContent = pack.detail[language] || pack.detail.en;
    card.hidden = !card.textContent.toLocaleLowerCase(language).includes(query);
    if (!card.hidden) count++;
  }
  return count;
}
