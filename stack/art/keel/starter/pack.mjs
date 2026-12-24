// Bundle the approved glTF in a self-contained, offline document.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';
import { measuredBounds } from './bounds.mjs';

const here=dirname(fileURLToPath(import.meta.url));
const root=resolve(here,'../../../..');
const [assetsDir,imagesDir,output]=process.argv.slice(2);
if (!output && imagesDir !== "--models-only")
  throw new Error("Usage: node pack.mjs <web directory> (--models-only | <render directory> <output.html>)");
const read=p=>readFileSync(p,'utf8');
const data=p=>readFileSync(p).toString('base64');
const shots=[
  ['closed','Закрытый корпус'],['nose','Носовая часть'],['open','Снятая крыша'],['cut','Вид в разрезе'],
  ['berth','Спальное место'],['table','Рабочий стол'],['water','Мойка и запасы'],
  ['aisle','На палубе'],['cockpit','Пилотское место'],['pilot','Из кресла'],['console','Приборы'],
  ['cryo','Криоархив'],['suit','Скафандр и трос'],['hatch','Замки шлюза'],
  ['dockAft','Подгонка муфты'],['engines','Парная тяга'],['mounts','Монтажные опоры'],['underside','Днище'],
];
function mesh(id){
  const file=join(assetsDir,id);
  execFileSync(process.env.GLTFPACK||'gltfpack',[
    '-i',file+'.glb','-o',file+'.web.glb','-cc','-kn','-km','-ke','-kv',
    '-vp','16','-vpf','-vt','16','-vtf','-vn','12','-vc','8',
  ]);
  return file+'.web.glb';
}
const keel = mesh('Keel-01');
const gauge = mesh('Gauge');
for (const file of [keel, gauge]) writeFileSync(file, await measuredBounds(readFileSync(file)));
if (imagesDir === "--models-only") process.exit(0);
function frame([id,title]){
  const image=execFileSync('ffmpeg',[
    '-loglevel','error','-i',join(imagesDir,id+'.png'),'-frames:v','1',
    '-q:v','2','-pix_fmt','yuvj444p','-f','image2pipe','-vcodec','mjpeg','-',
  ],{maxBuffer:32*1024*1024}).toString('base64');
  return {title,image};
}
const packed=await build({
  configFile:false,publicDir:false,logLevel:'warn',define:{'process.env.NODE_ENV':JSON.stringify('production')},
  build:{write:false,minify:true,lib:{entry:join(here,'viewer.js'),name:'Keel',formats:['iife']}},
});
const program=packed[0].output.find(file=>file.type==='chunk').code;
const texture=name=>data(join(root,'src/slices/directions/ship/flight/ui/web/assets/models',name));
const assets={
  dimensions:JSON.parse(read(join(assetsDir,'inspection.json'))),
  keel:data(keel),gauge:data(gauge),sky:texture('deepspace.jpg'),
  finish:texture('patina.png'),frames:shots.filter(([id])=>existsSync(join(imagesDir,id+".png"))).map(frame),
};
const fonts=join(root,'src/platform/web/public/licenses');
const content={
  CREDITS:[read(join(root,'node_modules/three/LICENSE')), ...['meshoptimizer-LICENSE.txt','tektur-OFL.txt','onest-OFL.txt'].map(name=>read(join(fonts,name)))].join('\n'),
  ONEST:data(join(root,'src/platform/web/fonts/Onest.woff2')),
  TEKTUR:data(join(root,'src/platform/web/fonts/Tektur.woff2')),
  BUNDLE:JSON.stringify(assets),
  CODE:program.replaceAll('</script','<\\/script'),
  STYLE:read(join(here,'viewer.css')),
};
const html=read(join(here,'viewer.html')).replace(/%%([A-Z]+)%%/g,(_,key)=>content[key]);
writeFileSync(output,html);
console.log('Saved',output,'('+Math.round(Buffer.byteLength(html)/1048576)+' MB)');
