import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import test from 'node:test';
import {build} from 'esbuild';

const cwd = import.meta.dirname;

test('Go dependencies respect the manager, domain and storage boundaries', () => {
  const list = execFileSync('go', ['list','-f','{{.ImportPath}} {{join .Imports " "}}','./...'], {cwd,encoding:'utf8'});
  const prefix = 'github.com/Invariant0x/hornhoof/v2/launch/';
  const allowed = new Map([
    ['manager', ['internal/companyname', 'internal/plan']],
    ['internal/device', ['internal/plan']],
  ]);
  for (const line of list.trim().split('\n')) {
    const [name,...imports] = line.split(' ');
    if (!name.startsWith(prefix)) continue;
    const from = name.slice(prefix.length);
    for (const target of imports) {
      if (target.startsWith(prefix)) {
        assert.ok(allowed.get(from)?.includes(target.slice(prefix.length)), from+' depends on '+target);
      }
      if (['internal/companyname','internal/tracker','internal/plan'].includes(from)) {
        assert.doesNotMatch(target, /^(net|os|syscall)(\/|$)/, from+' depends on '+target);
      }
    }
  }
});

test('the setup, shared workspace and schematic stay independent of game packs', async () => {
  const entryPoints = ['ui/picker.js','workspace/window.tsx','workspace/schematic.js'];
  const {metafile:{inputs}} = await build({
    absWorkingDir:cwd, entryPoints, bundle:true, packages:'external', format:'esm',
    external:['./runtime/*','/ui/runtime/*'], outdir:'out', write:false, metafile:true,
  });
  const visited = new Set();
  function visit(path, stack) {
    assert.ok(!stack.includes(path), 'Import cycle: '+[...stack,path].join(' -> '));
    if (visited.has(path)) return;
    visited.add(path);
    for (const dep of inputs[path]?.imports || []) {
      if (dep.kind === 'dynamic-import') continue;
      assert.doesNotMatch(dep.path, /^(workspace\/tracker\/|@xterm\/)|\/(AgentTerminal|Inbox)\.tsx$|\/runtime\//,
        path+' eagerly imports '+dep.path);
      if (!dep.external) visit(dep.path, [...stack,path]);
    }
  }
  for (const path of entryPoints) visit(path, []);
  for (const path of Object.keys(inputs)) {
    assert.doesNotMatch(path, /(^worlds\/|\/src\/world(-packs)?\/|^workspace\/(isometric|opening-city)\.)/);
  }
});

test('only the shell owns navigation and the wizard owns setup progression', async () => {
  const { readFile } = await import('node:fs/promises');
  const read = path => readFile(new URL(path, import.meta.url), 'utf8');
  const html = await read('ui/index.html');
  for (const id of ['game-brand', 'game-sections', 'workspace-account', 'version-mark', 'plans-step', 'plan-entry']) {
    assert.equal(html.split('id="' + id + '"').length - 1, 1, id);
  }
  assert.doesNotMatch(await read('ui/picker.js'), /\.append(?:Child)?\(plans\)|company-sheet/);
  assert.doesNotMatch(await read('ui/plans.js'), /wizard-plans|plans-step|openCompany|plan-back|skip-plan|plan-entry|company-sheet/);
  const {metafile:{inputs}} = await build({
    absWorkingDir:cwd, entryPoints:['workspace/subscriptions/Screen.tsx'], bundle:true,
    packages:'external', format:'esm', outdir:'out', write:false, metafile:true,
  });
  for (const path of Object.keys(inputs)) {
    assert.doesNotMatch(path, /^(workspace\/(navigation|window)\.tsx|ui\/(picker|plans|workspace-header)\.js|worlds\/)/);
    if (path.startsWith('workspace/subscriptions/')) {
      assert.doesNotMatch(await read(path), /<Navigation\b|<nav\b|game-topbar|game-sections|workspace-account|plans-step|plan-entry/);
    }
  }
});
