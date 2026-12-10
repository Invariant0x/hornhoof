// Shared vertices keep the printed fragments in register at both ends of the flight.
const vertices = [
  [0,0], [29,0], [72,0], [100,0],
  [0,57], [37,40], [64,62], [100,44],
  [0,100], [26,100], [74,100], [100,100],
];
const mesh = [
  [0,1,5], [0,5,4], [1,2,5], [2,6,5], [2,3,7], [2,7,6],
  [4,5,8], [5,9,8], [5,6,10], [5,10,9], [6,7,10], [7,11,10],
];
const facets = mesh.map(indices => {
  const points = indices.map(i => vertices[i]);
  const xs = points.map(p => p[0]), ys = points.map(p => p[1]);
  const x = Math.min(...xs), y = Math.min(...ys);
  const w = Math.max(...xs)-x, h = Math.max(...ys)-y;
  const polygon = points.map(([px,py]) => px+'% '+py+'%').join(',');
  // Only the triangle's bounding box becomes a snapshot, even at high pixel densities.
  return {
    box: `left:${x}%;top:${y}%;width:${w}%;height:${h}%`,
    print: `left:${-100*x/w}%;top:${-100*y/h}%;width:${10000/w}%;height:${10000/h}%;clip-path:polygon(${polygon})`,
    direction: 'peel ' + (x+w/2<50?'fan-left':'fan-right') + (y+h/2<50?' fan-up':' fan-down'),
    beat: Math.min(3,Math.floor((x+w/2+y+h/2)/50)),
  };
});

function inView(card) {
  const r = card.getBoundingClientRect();
  return r.width>0 && r.height>0 && r.bottom>0 && r.top<innerHeight && r.right>0 && r.left<innerWidth;
}

export function canPeel(source,destination) {
  return source && destination && CSS.supports('view-transition-class','peel') && inView(source) && inView(destination);
}

export function coverCard(card,forward) {
  const skin = document.createElement('span');
  skin.className = 'world-skin';
  skin.inert = true;
  skin.setAttribute('aria-hidden','true');
  const print = document.createElement('span');
  print.className = 'skin-print';
  const image = new Image();
  image.alt = '';
  const preview = card.querySelector('img');
  image.src = preview.currentSrc || preview.src;
  print.append(image);
  facets.forEach((facet,index) => {
    const shard = document.createElement('span'), face = print.cloneNode(true);
    shard.className = 'skin-shard';
    shard.style.cssText = facet.box;
    shard.style.viewTransitionName = 'world-facet-'+index;
    shard.style.viewTransitionClass = facet.direction+' beat-'+(forward?3-facet.beat:facet.beat);
    face.style.cssText = facet.print;
    shard.append(face);
    skin.append(shard);
  });
  card.append(skin);
  return skin;
}
