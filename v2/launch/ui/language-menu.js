import {messages} from './messages.js';

export function placeLanguage(host) {
  const languages = document.querySelector('.language-picker');
  if (languages.parentNode !== host) host.append(languages);
}

export function initLanguages(saved, change) {
  const trigger=document.getElementById('languages'), list=document.getElementById('locale-options');
  const options=Array.from(list.children);
  let selected=options.find(item=>item.dataset.id===saved) || options[0], active, prefix='', lastKey=0;

  function showSelection() {
    const id=selected.dataset.id;
    trigger.textContent=selected.textContent;
    trigger.setAttribute('aria-label',messages[id].language);
    list.setAttribute('aria-label',messages[id].language);
    for(const option of options) option.setAttribute('aria-selected',String(option===selected));
    document.documentElement.dir=selected.dir;
  }
  function highlight(item) {
    active?.removeAttribute('data-active');active=item;
    active.setAttribute('data-active','');
    trigger.setAttribute('aria-activedescendant',active.id);
    active.scrollIntoView({block:'nearest'});
  }
  function open() {
    trigger.focus({preventScroll:true});
    list.hidden=false;trigger.setAttribute('aria-expanded','true');highlight(selected);
  }
  function close() {
    list.hidden=true;trigger.setAttribute('aria-expanded','false');
    trigger.removeAttribute('aria-activedescendant');prefix='';
  }
  function choose(item) {
    selected=item;showSelection();close();change(item.dataset.id);
  }
  trigger.addEventListener('click',()=>list.hidden?open():close());
  trigger.addEventListener('blur',close);
  list.addEventListener('mousedown',event=>event.preventDefault());
  list.addEventListener('click',event=>{
    const item=event.target.closest('[role="option"]');
    if(item) choose(item);
  });
  document.addEventListener('pointerdown',event=>{
    if(!list.hidden && !trigger.parentElement.contains(event.target)) close();
  });
  trigger.addEventListener('keydown',event=>{
    if(event.ctrlKey||event.metaKey||event.altKey)return;
    const key=event.key, wasClosed=list.hidden;
    if(key==='Escape' || key==='Tab'){if(!wasClosed)close();return;}
    if(key==='Enter'||key===' '){
      event.preventDefault();
      if(wasClosed)open();else choose(active);
      return;
    }
    const arrows=['ArrowDown','ArrowUp','Home','End'];
    if(!arrows.includes(key) && key.length!==1)return;
    event.preventDefault();
    if(wasClosed)open();
    const index=options.indexOf(active);
    if(key==='Home')highlight(options[0]);
    else if(key==='End')highlight(options.at(-1));
    else if(key==='ArrowDown'||key==='ArrowUp'){
      if(!wasClosed)highlight(options[(index+(key==='ArrowDown'?1:-1)+options.length)%options.length]);
    }else{
      const now=performance.now();prefix=(now-lastKey<600?prefix:'')+key.toLocaleLowerCase();lastKey=now;
      const found=options.find(item=>item.textContent.toLocaleLowerCase().startsWith(prefix));
      if(found)highlight(found);
    }
  });
  showSelection();
  return selected.dataset.id;
}
