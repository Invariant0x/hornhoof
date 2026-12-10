// A single palette of round, soft-edged sprites serves both worlds.
const tones=8, sprite=8;
let atlas;
function grainAtlas() {
  if(atlas)return atlas;
  const tile=document.createElement('canvas');tile.width=32*sprite;tile.height=16*sprite;
  const ctx=tile.getContext('2d');if(!ctx)return null;
  const pixels=ctx.createImageData(tile.width,tile.height);
  const alpha=Uint8ClampedArray.from({length:sprite*sprite},(_,i)=>{
    const distance=Math.hypot(i%sprite-3.5,Math.floor(i/sprite)-3.5)/4;
    return 255*Math.max(0,Math.min(1,(1-distance)*2.4));
  });
  for(let color=0;color<512;color++){
    const x=(color%32)*sprite,y=(color>>5)*sprite;
    for(let row=0;row<sprite;row++)for(let col=0;col<sprite;col++){
      const i=4*((y+row)*tile.width+x+col);
      pixels.data[i]=((color>>6)&7)*255/7;
      pixels.data[i+1]=((color>>3)&7)*255/7;
      pixels.data[i+2]=(color&7)*255/7;
      pixels.data[i+3]=alpha[row*sprite+col];
    }
  }
  ctx.putImageData(pixels,0,0);atlas=tile;return atlas;
}

function sampleCard(card,columns,rows) {
  if(!card)return null;
  const box=card.getBoundingClientRect();
  if(!box.width||!box.height||box.bottom<=0||box.right<=0||box.top>=innerHeight||box.left>=innerWidth)return null;
  const image=card.querySelector('img'),photo=image.getBoundingClientRect();
  if(!image.naturalWidth||!photo.width||!photo.height)return null;
  const swatch=document.createElement('canvas');
  swatch.width=columns ?? Math.min(54,Math.ceil(box.width/5.5));
  swatch.height=rows ?? Math.min(36,Math.ceil(box.height/5.5));
  const ctx=swatch.getContext('2d',{willReadFrequently:true});
  if(!ctx)return null;
  const style=getComputedStyle(card);
  ctx.scale(swatch.width/box.width,swatch.height/box.height);
  ctx.fillStyle=style.getPropertyValue('--surface2');ctx.fillRect(0,0,box.width,box.height);
  const x=photo.left-box.left,y=photo.top-box.top;
  const scale=Math.max(photo.width/image.naturalWidth,photo.height/image.naturalHeight);
  ctx.save();ctx.beginPath();ctx.rect(x,y,photo.width,photo.height);ctx.clip();
  ctx.drawImage(image,x+(photo.width-image.naturalWidth*scale)/2,y+(photo.height-image.naturalHeight*scale)/2,image.naturalWidth*scale,image.naturalHeight*scale);
  ctx.restore();ctx.strokeStyle=style.getPropertyValue('--dust-light');ctx.lineWidth=3;ctx.strokeRect(1,1,box.width-2,box.height-2);
  try {
    const colors=ctx.getImageData(0,0,swatch.width,swatch.height).data;
    const tint=name=>parseInt(style.getPropertyValue(name).trim().slice(1),16);
    return {box,columns:swatch.width,rows:swatch.height,colors,light:tint('--dust-light'),dark:tint('--dust-dark')};
  } catch {return null;}
}

function mix(a,b,t){return a+(b-a)*t;}

function makeGrains(from,to,left,top) {
  const n=from.columns*from.rows,order=Array.from({length:n},(_,i)=>i);
  for(let i=n-1;i>0;i--){
    const j=Math.floor(Math.random()*(i+1));[order[i],order[j]]=[order[j],order[i]];
  }
  const grains=[],colors=new Uint16Array(n*tones);
  const glow=Array.from({length:tones},(_,k)=>.9*Math.sin(Math.PI*k/(tones-1)));
  const dx=to.box.left+to.box.width/2-from.box.left-from.box.width/2;
  const dy=to.box.top+to.box.height/2-from.box.top-from.box.height/2;
  const length=Math.hypot(dx,dy)||1;
  for(let i=0;i<n;i++){
    const j=order[i],u=(i%from.columns+Math.random())/from.columns,v=(Math.floor(i/from.columns)+Math.random())/from.rows;
    const endU=(j%to.columns+Math.random())/to.columns,endV=(Math.floor(j/to.columns)+Math.random())/to.rows;
    const lift=12+Math.random()*40,phase=Math.random();
    grains.push({
      x:from.box.left-left+u*from.box.width,y:from.box.top-top+v*from.box.height,
      endX:to.box.left-left+endU*to.box.width,endY:to.box.top-top+endV*to.box.height,
      spreadX:(u-.5)*90+(Math.random()-.5)*50+dy/length*lift,
      spreadY:(v-.5)*74+(Math.random()-.5)*42-dx/length*lift,
      curl:(Math.random()-.5)*34,size:1.6+Math.random()*2.4,
      leave:.015+.13*phase+.08*(dx>=0?u:1-u),land:.78+.17*endV+.04*phase,
    });
    const bright=Math.random()<.45,a=bright?from.light:from.dark,b=bright?to.light:to.dark;
    for(let k=0;k<tones;k++){
      const t=k/(tones-1);
      let index=0;
      for(let ch=0;ch<3;ch++){
        const shift=16-8*ch,rgb=mix(from.colors[i*4+ch],to.colors[j*4+ch],t);
        index=(index<<3)|Math.round(mix(rgb,mix((a>>shift)&255,(b>>shift)&255,t),glow[k])*7/255);
      }
      colors[i*tones+k]=index;
    }
  }
  return {grains,colors};
}

function particleFlight(from,to) {
  const brush=grainAtlas();if(!brush)return null;
  const margin=108;
  const left=Math.max(0,Math.floor(Math.min(from.box.left,to.box.left)-margin));
  const top=Math.max(0,Math.floor(Math.min(from.box.top,to.box.top)-margin));
  const width=Math.min(innerWidth,Math.ceil(Math.max(from.box.right,to.box.right)+margin))-left;
  const height=Math.min(innerHeight,Math.ceil(Math.max(from.box.bottom,to.box.bottom)+margin))-top;
  if(width<=0||height<=0)return null;
  const canvas=document.createElement('canvas'),ratio=Math.min(devicePixelRatio||1,2);
  canvas.className='world-particles';canvas.inert=true;canvas.setAttribute('aria-hidden','true');
  Object.assign(canvas.style,{left:left+'px',top:top+'px',width:width+'px',height:height+'px'});
  canvas.width=Math.ceil(width*ratio);canvas.height=Math.ceil(height*ratio);
  const ctx=canvas.getContext('2d');if(!ctx)return null;
  const {grains,colors}=makeGrains(from,to,left,top);
  ctx.scale(ratio,ratio);
  document.body.append(canvas);
  let frame=0;
  function play(duration) {
    const start=performance.now();
    function draw(now) {
      const elapsed=Math.min(1,(now-start)/duration);
      ctx.clearRect(0,0,width,height);
      ctx.globalAlpha=Math.max(0,Math.min(1,elapsed/.12,(1-elapsed)/.12));
      for(let i=0;i<grains.length;i++){
        const g=grains[i],t=Math.max(0,Math.min(1,(elapsed-g.leave)/(g.land-g.leave)));
        const travel=t*t*(3-2*t),spray=4*t*(1-t),twist=spray*(1-2*t)*g.curl;
        const x=mix(g.x,g.endX,travel)+spray*g.spreadX+twist;
        const y=mix(g.y,g.endY,travel)+spray*g.spreadY-twist;
        const size=g.size*(1+.12*spray),color=colors[i*tones+Math.round(t*(tones-1))];
        ctx.drawImage(brush,(color%32)*sprite,(color>>5)*sprite,sprite,sprite,x-size/2,y-size/2,size,size);
      }
      if(elapsed<1)frame=requestAnimationFrame(draw);
    }
    frame=requestAnimationFrame(draw);
  }
  return {play,remove(){
    cancelAnimationFrame(frame);
    canvas.remove();
  }};
}

// Tag only the two participants before the browser captures the departing world.
export function prepareFlight(source, destination) {
  const from = sampleCard(source);
  if (!from || !destination) return null;
  source.dataset.dust = 'source';
  destination.dataset.dust = 'destination';
  let flight;
  return {
    capture() {
      const to = sampleCard(destination, from.columns, from.rows);
      if (to) flight = particleFlight(from, to);
    },
    play(duration) { flight?.play(duration); },
    remove() {
      flight?.remove();
      delete source.dataset.dust;
      delete destination.dataset.dust;
    },
  };
}
