import {display} from './display.js';

const byId=id=>document.getElementById(id);
const bundle=byId('bundle');
const data=JSON.parse(bundle.textContent);
bundle.remove();
const frames=data.frames;
const tabs=[
  ['view','Обзор','M12 2 22 7.5V17L12 22 2 17V7.5Z M12 22V12.5M2 7.5l10 5 10-5M7 5l10 5'],
  ['equipment','Внутри','M2 18V9l4-5h12l4 5v9H2ZM3 9h18M7 9l2-5m8 5-2-5M6 15h4m4 0h4'],
  ['home','Быт','M2 18V5M22 18V10H9V15M2 15H22M2 9H7V12H2'],
  ['layers','Сборка','M12 2 2 8l10 5 10-5ZM2 12l10 5 10-5M2 16l10 5 10-5'],
  ['port','Шлюзы','M8 2h8l6 6v8l-6 6H8l-6-6V8Z M12 6a6 6 0 1 0 0 12 6 6 0 1 0 0-12ZM12 6v12'],
  ['drives','Тяга','M5 3h4v7l2 6H3l2-6ZM15 3h4v7l2 6h-8l2-6ZM7 19v3M17 19v3M5 10h4M15 10h4'],
];
const menus={
  view:[['open','Разрез'],['hull','Корпус'],['nose','Нос'],['belly','Днище'],['top','Сверху']],
  equipment:[['helm','Пульт'],['pilot','Из кресла'],['archive','Архив'],['suit','Скафандр'],['inside','Корма']],
  home:[['berth','Койка'],['desk','Стол'],['water','Мойка'],['supply','Груз']],
  layers:[['frame','Каркас'],['systems','Оснащение'],['items','Предметы']],
  port:[['L','Левый'],['Aft','Корма'],['R','Правый']],
  mount:[['shut','Закрыт'],['clear','Проём'],['fit','Стыковка']],
};
const notes={
  open:'Крыша снята  ·  Свободный проход между шлюзами',
  hull:'Вращайте корабль мышью или пальцем',
  nose:'Наклонное остекление и дальномер сближения',
  belly:'Защита днища и сервисные панели',
  top:'Поперечная ось проходит через оба бортовых шлюза',
  helm:'Один пилотский пост',
  pilot:'Вид с места пилота',
  archive:'Криокассета в защищённой раме',
  suit:'Скафандр и страховочный трос',
  inside:'Вид из закрытой кабины',
  berth:'Складная койка и полка с личными вещами',
  desk:'Стол с местным освещением',
  water:'Узел питьевой воды',
  supply:'Закреплённый груз и средства спасения',
  frame:'01  /  Несущий корпус и силовые установки',
  systems:'02  /  Пульт, кресло, системы и криокассета',
  items:'03  /  Посуда, снаряжение и запас на рейс',
};
const state={tab:'view',view:'hull',equipment:'helm',layers:'frame',home:'berth',folded:false,port:'L',mount:'fit',L:true,R:true};
const pressed=(el,on)=>el.setAttribute('aria-pressed',String(on));
if(location.hash==='#nose')state.view='nose';
if(location.hash==='#cabin')state.tab='home';
let viewer;
let photos=false;
let frame=0;
let magnification=1;
let shift=[0,0];

let spinning=false;
let spinFrame=0;
function orbit(on) {
  spinning=on&&!!viewer&&!photos;
  pressed(byId('orbit'),spinning);
  cancelAnimationFrame(spinFrame);
  if(!spinning)return;
  let last=performance.now();
  function step(t) {
    if(!spinning)return;
    if(t-last>32){
      viewer.rotate(-Math.min(t-last,65)*(innerWidth<innerHeight ? -.00036 : .00095),0);
      last=t;
    }
    spinFrame=requestAnimationFrame(step);
  }
  spinFrame=requestAnimationFrame(step);
}
function select(group,key){
  orbit(false);
  const old=state[group];
  state[group]=key;
  if(group==='tab') showMenu();
  refresh();
  const move=group!=='mount'&&group!=='folded'&&group!=='L'&&group!=='R'&&(group!=='layers'||old===key);
  viewer?.update(state,move);
}
function button(parent,group,id,label,icon=''){
  const control=document.createElement('button');
  if(icon) control.innerHTML='<svg viewBox="0 0 24 24" aria-hidden="true"><path d="'+icon+'"/></svg>';
  control.append(label);
  control.dataset.group=group;
  control.dataset.value=String(id);
  if(group==='mount'||group==='folded'||group==='L'||group==='R') control.className='operation';
  control.onclick=()=>select(group,id===true?!state[group]:id);
  parent.append(control);
}
function showMenu(){
  const menu=byId('options');
  menu.replaceChildren();
  menu.classList.toggle('split',state.tab==='port');
  if(state.tab==='drives'){
    button(menu,'L',true,'Левый');
    button(menu,'R',true,'Правый');
    return;
  }
  for(const option of menus[state.tab])button(menu,state.tab,...option);
  if(state.tab==='home'){
    menu.append(document.createElement('span'));
    button(menu,'folded',true,'Сложить');
  }
  if(state.tab==='port'){
    menu.append(document.createElement('span'));
    for(const option of menus.mount) button(menu,'mount',...option);
  }
}
function refresh(){
  for(const el of document.querySelectorAll('button[data-group]')){
    const {group,value}=el.dataset;
    pressed(el,String(state[group])===value);
    if(group==='folded'){
      el.textContent=state.folded?'Разложить':'Сложить';
      el.hidden=state.home!=='berth';
      el.previousElementSibling.hidden=el.hidden;
    }
    if(group==='L'||group==='R') {
      const side=group==='L'?'левый':'правый';
      el.textContent=(state[group]?'Снять ':'Вернуть ')+side;
      pressed(el,!state[group]);
    }
  }
  let note=notes[state[state.tab]];
  if (state.tab==='port'){
    const info=data.dimensions.ports[state.port];
    const metres=v=>v.toFixed(2).replace('.',',')+' м';
    const diameter='Проход Ø '+metres(info.hatch.radius*2);
    if(state.mount==='fit')note=diameter+'  ·  Ответная муфта '+metres(info.reach);
    else if(state.mount==='clear') note=diameter+'  ·  Порог '+Math.round(100*(info.hatch.centre[2]-info.hatch.radius))+' см';
    else note='Съёмная крышка шлюза';
  }
  if(state.tab==='drives')note=state.L&&state.R?'Два съёмных двигателя':'Посадочные опоры остаются на корпусе';
  byId('message').textContent=note;
}

function positionPhoto(){
  const limitX=(magnification-1)*innerWidth*.5;
  const limitY=(magnification-1)*innerHeight*.5;
  shift[0]=Math.max(-limitX,Math.min(limitX,shift[0]));
  shift[1]=Math.max(-limitY,Math.min(limitY,shift[1]));
  byId('photo').classList.toggle('enlarged',magnification>1);
  byId('picture').style.transform='translate('+shift[0]+'px,'+shift[1]+'px) scale('+magnification+')';
}
function changePhoto(delta){
  frame=(frame+frames.length+delta)%frames.length;
  const slide=frames[frame];
  const el=byId('picture');
  el.alt=slide.title;
  el.src='data:image/jpeg;base64,'+slide.image;
  byId('caption').innerHTML='<b>'+String(frame+1).padStart(2,'0')+' / '+frames.length+'</b>'+slide.title;
  magnification=1;
  shift=[0,0];
  positionPhoto();
}
function switchMode(on){
  orbit(false);
  photos=on;
  document.body.classList.toggle('photos',on);
  byId('photo').hidden=!on;
  byId('scene').hidden=on;
  document.querySelector('.gallery').hidden=!on;
  pressed(byId('model'),!on);
  pressed(byId('stills'),on);
  if(on)changePhoto(0);
  else viewer?.fit();
}
function zoom(direction){
  if(!photos){viewer?.zoom(direction);return}
  magnification=Math.max(1,Math.min(4,magnification*(direction>0?1.3:1/1.3)));
  positionPhoto();
}
function gestures(){
  const holder=byId('photo');
  let start=null;
  holder.addEventListener('wheel',evt=>{evt.preventDefault();zoom(-evt.deltaY)},{passive:false});
  holder.onpointerdown=evt=>{
    holder.setPointerCapture(evt.pointerId);
    start=[evt.clientX,evt.clientY,...shift];
  };
  holder.onpointermove=evt=>{
    if(!start||magnification<=1)return;
    shift=[start[2]+evt.clientX-start[0],start[3]+evt.clientY-start[1]];
    positionPhoto();
  };
  holder.onpointercancel=()=>{start=null};
  holder.onpointerup=evt=>{
    if(!start)return;
    const dx=evt.clientX-start[0],dy=evt.clientY-start[1];
    if(Math.hypot(dx,dy)<6){
      magnification=magnification>1?1:2;
      shift=[innerWidth*.5-evt.clientX,innerHeight*.5-evt.clientY];
      positionPhoto();
    }else if(magnification===1&&Math.abs(dx)>42)changePhoto(dx<0?1:-1);
    start=null;
  };
}
function wire(){
  document.querySelector('.mode').hidden=frames.length===0;
  for(const tab of tabs)button(byId('tabs'),'tab',...tab);
  showMenu();
  refresh();
  gestures();
  byId('orbit').onclick=()=>orbit(!spinning);
  document.addEventListener('visibilitychange',()=>{if(document.hidden)orbit(false)});
  for(const event of ['pointerdown','wheel','keydown']){
    document.addEventListener(event,evt=>{
      if(!byId('orbit').contains(evt.target))orbit(false);
    },{capture:true,passive:true});
  }
  byId('prev').onclick=()=>changePhoto(-1);
  byId('next').onclick=()=>changePhoto(1);
  byId('expand').hidden=!document.fullscreenEnabled;
  byId('expand').onclick=async()=>{
    if(document.fullscreenElement)await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  };
  byId('model').onclick=()=>switchMode(false);
  byId('stills').onclick=()=>{if(frames.length)switchMode(true)};
  byId('reset').onclick=()=>photos?changePhoto(0):viewer?.fit();
  byId('closer').onclick=()=>zoom(1);
  byId('farther').onclick=()=>zoom(-1);
  window.addEventListener('keydown',evt=>{
    if(evt.altKey||evt.ctrlKey||evt.metaKey)return;
    const horizontal=Number(evt.key==='ArrowRight')-Number(evt.key==='ArrowLeft');
    const vertical=Number(evt.key==='ArrowUp')-Number(evt.key==='ArrowDown');
    if(horizontal||vertical){
      if(photos)changePhoto(horizontal||-vertical);
      else viewer?.rotate(horizontal,vertical);
    }else if(evt.key==='='||evt.key==='+')zoom(1);
    else if(evt.key==='-')zoom(-1);
    else if(evt.key==='0')byId('reset').click();
    else if(evt.key==='Escape'&&photos&&viewer)switchMode(false);
    else return;
    evt.preventDefault();
  });
}

function offline(){
  byId('loading').hidden=true;
  byId('model').disabled=true;
  byId('notice').hidden=false;
  if(!frames.length){byId('notice').textContent='Для осмотра нужен браузер с WebGL 2. Можно открыть «Киль 01.glb» в 3D-просмотрщике.';return;}
  byId('notice').textContent='3D недоступно. Открыты кадры из Blender.';
  switchMode(true);
}
async function init(){
  wire();
  const canvas=byId('scene');
  canvas.addEventListener('webglcontextlost',offline);
  try{
    viewer=await display(canvas,data);
    await document.fonts.ready;
    viewer.update(state);
    byId('loading').hidden=true;
    document.body.dataset.ready='true';
    if(state.tab==='view'&&state.view==='hull'&&!matchMedia('(prefers-reduced-motion: reduce)').matches){
      orbit(true);
      const end=()=>{if(spinning)orbit(false)};
      const stop=setTimeout(end,4300);
      document.addEventListener('pointerdown',()=>clearTimeout(stop),{once:true});
    }
  }catch(error){
    console.error(error);
    offline();
  }
}
init();
