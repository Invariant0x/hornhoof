// Prepare licensed thumbnails and theme tokens on the build machine.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { builtinSkin } from '../../apps/web/src/skins/registry.ts';

const root = import.meta.dirname;
const sources = {repo: resolve(root, '../..'), art: process.env.HORNHOOF_ARTWORK || join(homedir(), 'HornhoofArtWork')};
function source(ref) {
  const [scope, path] = ref.split(':');
  return join(sources[scope], path);
}
for (const entry of readdirSync(join(root,'worlds'), {withFileTypes:true}).filter(item => item.isDirectory())) {
  const dir = join(root,'worlds',entry.name), out = join(dir,'art');
  rmSync(out,{recursive:true,force:true});
  mkdirSync(out,{recursive:true});
  const assets = JSON.parse(readFileSync(join(dir,'assets.json'),'utf8'));
  // The official site frame already contains the licensed Onest and Tektur files.
  if (assets.siteFonts) {
    const frame = readFileSync(join(root, 'frame.html'), 'utf8');
    for (const family of assets.siteFonts) {
      const face = frame.split("@font-face { font-family: '" + family + "';")[1];
      const base64 = face?.match(/base64,([A-Za-z0-9+/=]+)\)/)?.[1];
      if (!base64) throw new Error('Missing site font: ' + family);
      writeFileSync(join(out, family + '.woff2'), Buffer.from(base64, 'base64'));
    }
  }
  for (const [dest,ref] of Object.entries(assets.files)) copyFileSync(source(ref),join(out,dest));
  execFileSync('ffmpeg',['-y','-v','error','-i',source(assets.preview.source),'-vf',assets.preview.filter,'-frames:v','1','-q:v','2',join(out,'preview.jpg')]);
  const skin = assets.sourceSkin && builtinSkin(assets.sourceSkin);
  if (assets.sourceSkin && !skin) throw new Error('Missing approved skin: '+assets.sourceSkin);
  const tokens = Object.entries(skin?.colors || {}).map(([key,value]) => '  --'+key.replaceAll('_','-')+': '+value+';');
  for (const [role,families] of Object.entries(skin?.fonts || {})) tokens.push('  --f-'+role+': '+families.join(', ')+';');
  if (assets.kit) {
    const manifest = source(assets.kit.manifest);
    const kit = JSON.parse(readFileSync(manifest, 'utf8'));
    for (const slot of assets.kit.slots) {
      const art = kit.slots[slot];
      const dest = slot + '.webp';
      copyFileSync(resolve(manifest, '..', art.file), join(out, dest));
      const url = 'url("/worlds/' + entry.name + '/art/' + dest + '")';
      const value = art.slice ? url + ' ' + art.slice + ' / ' + art.width + ' / ' + (art.outset || '0') + ' ' + (art.repeat || 'stretch') : url;
      tokens.push('  --kit-' + slot + ': ' + value + ';');
      if (art.size) tokens.push('  --kit-' + slot + '-size: ' + art.size + ';');
    }
    for (const [key,value] of Object.entries(kit.colors)) tokens.push('  --kit-color-'+key+': '+value+';');
  }
  const variables = ':root[data-world="' + entry.name + '"] {\n' +
    (skin ? '  color-scheme: '+skin.scheme+';\n' : '') + tokens.join('\n') + '\n}\n';
  const style = readFileSync(join(dir, 'theme.css'), 'utf8').replaceAll('@art/', '/worlds/' + entry.name + '/art/');
  writeFileSync(join(out,'look.css'), variables + style);
  writeFileSync(join(out,'warm.json'), JSON.stringify((assets.kit?.slots || []).map(slot => '/worlds/' + entry.name + '/art/' + slot + '.webp')));
}
