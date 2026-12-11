import {gzipSync} from 'node:zlib';
// Prepare licensed thumbnails and theme tokens on the build machine.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { COLOR_TOKENS, CUT_TOKEN } from '../../apps/web/src/skins/roles.ts';
import { builtinSkin } from '../../apps/web/src/skins/registry.ts';

import { PLAN_PROVIDERS, PLAN_NAMES } from '../../apps/web/src/personal-plans.ts';
import {buildWindow} from './workspace/build-window.mjs';
import {prepareChrome} from './workspace/chrome-css.mjs';
import { bundle, prepareRuntimeArt } from './workspace/build.mjs';
import { prepareTemplateArt } from './template-art.mjs';
import { COMPANY_TEMPLATES } from '../../packages/protocol/src/catalog.ts';
import { LOCALES } from '../../packages/protocol/src/locales.ts';
import { messages } from './ui/messages.js';

const root = import.meta.dirname;
const sources = {repo: resolve(root, '../..'), art: process.env.HORNHOOF_ARTWORK || join(homedir(), 'HornhoofArtWork')};
function source(ref) {
  const [scope, path] = ref.split(':');
  return join(sources[scope], path);
}
const {version} = JSON.parse(readFileSync(join(sources.repo,'package.json'),'utf8'));
writeFileSync(join(root,'ui/version.txt'),version);
copyFileSync(join(sources.repo,'apps/web/src/ui/version-mark.css'),join(root,'ui/version-mark.css'));
const personalLogin = {claude:'console', codex:'device', kimi:'device', glm:'model', antigravity:'console'};
const providers = PLAN_PROVIDERS.map(id => {
  if (!personalLogin[id]) throw Error('Missing connection method for ' + id);
  return {id, name:PLAN_NAMES[id], method:personalLogin[id]};
});
providers.push({id:'custom_api', name:'API', method:'model', custom:true}, {id:'local_model', name:'Local model', method:'model', custom:true});
writeFileSync(join(root, 'internal/plan/providers.json'), JSON.stringify(providers));
const locales = LOCALES.filter(locale => Object.hasOwn(messages,locale.id));
writeFileSync(join(root,'ui/locales.json'),JSON.stringify(locales.map(({id,name,dir}) => ({id,name,dir}))));
const languages = await Promise.all(locales.map(async ({id}) =>
  [id, await import('../../apps/web/src/i18n/company-templates.' + id + '.ts')]));
const starters = [{key:'', departments:[]}, ...COMPANY_TEMPLATES];
const templates = starters.map(({key, departments}) => {
  const labels = Object.fromEntries(languages.map(([language, text]) => [language, {
    ...text.companyTemplateText[key || 'empty'],
    departments: departments.map(d => d.name || text.departmentText[d.template].name),
  }]));
  return {key, labels, products:departments.reduce((n,d)=>n+(d.products?.length || 0),0)};
});
writeFileSync(join(root, 'ui/company-templates.json'), JSON.stringify(templates));
copyFileSync(source('repo:.github/assets/logo.svg'), join(root, 'ui/favicon.svg'));
rmSync(join(root,'ui/runtime'),{recursive:true,force:true});
await bundle(join(root,'workspace/schematic.js'),join(root,'ui/runtime/schematic.js'));
await buildWindow(root);
await bundle(join(root,'ui/picker.js'),join(root,'ui/entry.js'),['./runtime/*','/ui/runtime/*']);
prepareChrome(root,sources.repo);
const sharedStyles=readFileSync(join(root,'ui/picker.css'),'utf8')+readFileSync(join(root,'ui/runtime/chrome.css'),'utf8');
copyFileSync(join(sources.repo,'node_modules/@xterm/xterm/LICENSE'),join(root,'ui/runtime/xterm-LICENSE.txt'));
for (const entry of readdirSync(join(root,'worlds'), {withFileTypes:true}).filter(item => item.isDirectory())) {
  const dir = join(root,'worlds',entry.name), out = join(dir,'art');
  rmSync(out,{recursive:true,force:true});
  mkdirSync(out,{recursive:true});
  const world=JSON.parse(readFileSync(join(dir,'world.json'),'utf8'));
  if(world.availability==='soon'){
    const image=join(dir,'preview.webp');
    copyFileSync(image,join(out,'preview-576.webp'));
    execFileSync('cwebp',['-quiet','-resize','288','0','-q','78',image,'-o',join(out,'preview-288.webp')]);
    continue;
  }
  const assets = JSON.parse(readFileSync(join(dir,'assets.json'),'utf8'));
  for (const [dest,ref] of Object.entries(assets.files)) copyFileSync(source(ref),join(out,dest));
  for (const [image, crop] of Object.entries(assets.preview.scenes || {})) {
    execFileSync('cwebp', ['-quiet', '-crop', ...crop.map(String), '-resize', '880', '0', '-q', '78',
      source(assets.preview.source), '-o', join(out, image)]);
  }
  const {scenarios,engine}=world;
  if (engine) {
    const runtime = join(out,'runtime');
    prepareRuntimeArt(runtime,assets.runtimeArt || {},sources.art,entry.name,assets.textureSamples);
    await bundle(join(dir,'runtime.js'),join(runtime,'world.js'));
  }
  for (const scenario of scenarios) {
    for (const file of new Set(Object.values(scenario.art))) {
      execFileSync('cwebp', ['-quiet', '-resize', '432', '0', '-q', '78', join(out, file), '-o',
        join(out, 'small-' + file)]);
    }
  }
  const starts = prepareTemplateArt(assets.templateArt, starters, dir, out, sources.art, languages.map(([id]) => id));
  writeFileSync(join(out,'templates.json'), JSON.stringify(starts));
  const temp = join(out, 'preview.png');
  try {
    execFileSync('ffmpeg',['-v','error','-i',source(assets.preview.source),'-vf',assets.preview.filter,'-frames:v','1',temp]);
    for (const width of [288,576]) {
      execFileSync('cwebp',['-quiet','-resize',String(width),'0','-q','82',temp,'-o',join(out,'preview-'+width+'.webp')]);
    }
  } finally { rmSync(temp,{force:true}); }
  const skin = assets.sourceSkin && builtinSkin(assets.sourceSkin);
  if (assets.sourceSkin && !skin) throw new Error('Missing approved skin: '+assets.sourceSkin);
  const style = readFileSync(join(dir, 'theme.css'), 'utf8').replaceAll('@art/', '/worlds/' + entry.name + '/art/');
  const used = new Set(Array.from((sharedStyles + style).matchAll(/var\(--([\w-]+)/g), match => match[1]));
  const tokens = [];
  for (const [role,value] of Object.entries(skin?.colors || {})) {
    const names = new Set([COLOR_TOKENS[role], '--'+role.replaceAll('_','-')]);
    for (const name of names) if (used.has(name.slice(2))) tokens.push('  '+name+': '+value+';');
  }
  if (skin && used.has(CUT_TOKEN.slice(2))) tokens.push('  '+CUT_TOKEN+': '+skin.cut+';');
  for (const [role,families] of Object.entries(skin?.fonts || {})) if (used.has('f-'+role)) tokens.push('  --f-'+role+': '+families.join(', ')+';');
  if (assets.kit) {
    const manifest = source(assets.kit.manifest);
    const kit = JSON.parse(readFileSync(manifest, 'utf8'));
    for (const slot of [...assets.kit.slots,...(assets.kit.workspace || [])]) {
      const art = kit.slots[slot];
      const dest = slot + '.webp';
      copyFileSync(resolve(manifest, '..', art.file), join(out, dest));
      const url = 'url("/worlds/' + entry.name + '/art/' + dest + '")';
      const value = art.slice ? url + ' ' + art.slice + ' / ' + art.width + ' / ' + (art.outset || '0') + ' ' + (art.repeat || 'stretch') : url;
      tokens.push('  --kit-' + slot + ': ' + value + ';');
      if (art.size) tokens.push('  --kit-' + slot + '-size: ' + art.size + ';');
    }
    for (const [key,value] of Object.entries(kit.colors)) if (used.has('kit-color-'+key)) tokens.push('  --kit-color-'+key+': '+value+';');
  }
  const variables = ':root[data-world="' + entry.name + '"] {\n' +
    (skin ? '  color-scheme: '+skin.scheme+';\n' : '') + tokens.join('\n') + '\n}\n';
  writeFileSync(join(out,'look.css'), variables + style);
  writeFileSync(join(out,'warm.json'), JSON.stringify((assets.kit?.slots || []).map(slot => '/worlds/' + entry.name + '/art/' + slot + '.webp')));
}


// Static text is compressed once on the build machine so the first player pays no compression cost.
for (const name of ['entry.js',...readdirSync(join(root,'ui/runtime'),{recursive:true}).map(path=>'runtime/'+path)]) {
  if (!/\.(js|css)$/.test(name)) continue;
  const path=join(root,'ui',name),data=readFileSync(path);
  if(data.length>=1024)writeFileSync(path+'.gz',gzipSync(data,{level:9}));
}
