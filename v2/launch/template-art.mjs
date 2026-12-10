// Both the thumbnail and the opening view come from the same rendered template.
import {execFileSync} from 'node:child_process';
import {copyFileSync, existsSync, readFileSync, rmSync} from 'node:fs';
import {join} from 'node:path';
import {MASTER_TILE_WIDTH} from '../../apps/web/src/world/art-contract.ts';

function nileScene(recipe, artRoot, out, file, lots) {
  const cols = Math.min(4, Math.ceil(Math.sqrt(lots.length * 1.6)));
  const rows = Math.ceil(lots.length / (cols || 1));
  const spacing = Math.min(208, 685 / (cols || 1));
  const inputs = ['-i', join(out, 'empty.webp')];
  const width = 880, scale = width / (recipe.tilesAcross * MASTER_TILE_WIDTH);
  const resize = `scale=round(iw*${scale}):-1`;
  const layers = [`[0:v]scale=${width}:496[base0]`];
  function overlay(path, filter, x, y) {
    const n = inputs.length / 2;
    inputs.push('-i', path);
    layers.push(`[${n}:v]${filter}[item${n}]`,
      `[base${n-1}][item${n}]overlay=${Math.round(x)}:${Math.round(y)}[base${n}]`);
  }
  for (const [i,lot] of lots.entries()) {
    const path = join(artRoot, 'final/buildings', recipe.lots[lot]);
    const {groundAnchor:[ax,ay]} = JSON.parse(readFileSync(path+'.json'));
    const row = Math.floor(i / cols), inRow = Math.min(cols, lots.length - row*cols);
    const x = 410 + ((i % cols) - (inRow-1)/2)*spacing - row*14;
    const y = rows===1 ? 276 : 194 + row*160/(rows-1);
    const shadow = path.endsWith('/complete') ? path.replace(/complete$/, 'shadow.png') : path+'_shadow.png';
    if (existsSync(shadow)) overlay(shadow,resize,x-ax*scale,y-ay*scale);
    overlay(path+'.png',resize,x-ax*scale,y-ay*scale);
  }
  const actor = join(artRoot, recipe.actor);
  const {frameW,frameH,anchor:[ax,ay]} = JSON.parse(readFileSync(actor+'.json'));
  overlay(actor+'.png', `crop=${frameW}:${frameH}:0:0,${resize}`,
    403-ax*scale, (lots.length ? 408 : 335)-ay*scale);
  const png = join(out, file + '.png');
  try {
    execFileSync('ffmpeg',['-y','-loglevel','error','-filter_complex_threads','1',...inputs,
      '-filter_complex',layers.join(';'),'-map',`[base${inputs.length/2-1}]`,'-frames:v','1',png]);
    execFileSync('cwebp',['-quiet','-q','80',png,'-o',join(out,file)]);
  } finally { rmSync(png,{force:true}); }
}

export function prepareTemplateArt(recipe, templates, dir, out, artRoot, languages) {
  const starts = {};
  for (const {key, departments} of templates) {
    const id = key || 'empty', art = {};
    let buildings = departments.map(d => d.template);
    if (recipe.captures) {
      for (const lang of key ? languages : ['en']) {
        art[lang] = `template-${id}-${lang}.webp`;
        copyFileSync(join(dir,recipe.captures,`${id}-${lang}.webp`),join(out,art[lang]));
      }
    } else {
      buildings = departments.flatMap(d => [d.template,...(d.products || []).map(()=>'product')]);
      art.en = 'template-'+id+'.webp';
      nileScene(recipe,artRoot,out,art.en,buildings);
    }
    for (const file of Object.values(art)) {
      execFileSync('cwebp',['-quiet','-resize','432','0','-q','76',join(out,file),'-o',join(out,'small-'+file)]);
    }
    starts[key] = {art,buildings};
  }
  return starts;
}
