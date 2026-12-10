import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
import {prepareTemplateArt} from './template-art.mjs';

function solid(file, size, color) {
  execFileSync('ffmpeg', ['-loglevel','error','-f','lavfi','-i',`color=${color}:s=${size}`,'-frames:v','1',file]);
}

function colorWidth(file, channel) {
  const pixels = execFileSync('ffmpeg', ['-loglevel','error','-i',file,'-f','rawvideo','-pix_fmt','rgb24','-'], {maxBuffer: 2_000_000});
  let left = 880, right = -1;
  for (let i = 0; i < pixels.length; i += 3) {
    if (pixels[i+channel] - pixels[i+1-channel] < 150) continue;
    const x = (i / 3) % 880;
    left = Math.min(left,x);
    right = Math.max(right,x);
  }
  return right-left+1;
}

test('a resident and a three-tile building keep their game scale on the same riverbank', t => {
  const dir = mkdtempSync(join(tmpdir(),'nile-art-'));
  t.after(() => rmSync(dir,{recursive:true,force:true}));
  const buildings = join(dir,'final/buildings');
  mkdirSync(buildings,{recursive:true});
  solid(join(dir,'ground.png'),'880x496','black');
  execFileSync('cwebp',['-quiet',join(dir,'ground.png'),'-o',join(dir,'empty.webp')]);
  solid(join(dir,'resident.png'),'192x256','lime');
  solid(join(buildings,'shrine.png'),'720x960','red');
  writeFileSync(join(dir,'resident.json'),JSON.stringify({frameW:192,frameH:256,anchor:[96,236]}));
  writeFileSync(join(buildings,'shrine.json'),JSON.stringify({groundAnchor:[360,779]}));

  const recipe = {tilesAcross:22,actor:'resident',lots:{operations:'shrine'}};
  const templates = [{key:'',departments:[]},{key:'team',departments:[{template:'operations'}]}];
  prepareTemplateArt(recipe,templates,dir,dir,dir,['en']);
  const empty = join(dir,'template-empty.webp'), team = join(dir,'template-team.webp');
  // An 880 px view of 22 tiles gives 40 px per tile. Master artwork has 240 px per tile.
  for (const image of [empty,team]) {
    const width = colorWidth(image,1);
    assert.ok(Math.abs(width-32) <= 2, `resident width ${width}, expected 32 +/- 2 in ${image}`);
  }
  assert.ok(Math.abs(colorWidth(team,0)-120) <= 2, 'three-tile shrine');
});
