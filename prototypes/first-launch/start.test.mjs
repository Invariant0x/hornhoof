import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const script = fileURLToPath(new URL('./start.mjs', import.meta.url));

test('shows the terminal command in English', () => {
  const help = execFileSync(process.execPath, [script, '--help'], { encoding: 'utf8' });
  assert.equal(help.trim(), 'Usage: node start.mjs');
});

test('starts in English under a Russian system locale', { timeout: 8000 }, async t => {
  const child = spawn(process.execPath, [script], {
    env: { ...process.env, LANG: 'ru_RU.UTF-8', LC_ALL: 'ru_RU.UTF-8' },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const closed = once(child, 'close');
  t.after(async () => { child.kill(); await closed; });
  let output = '';
  let errors = '';
  child.stderr.on('data', chunk => { errors += chunk; });
  const url = await new Promise((resolve, reject) => {
    child.stdout.setEncoding('utf8').on('data', chunk => {
      output += chunk;
      const address = output.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
      if (address) resolve(address);
    });
    child.once('close', () => reject(new Error(errors || output)));
  });
  assert.ok(output.includes('HORNHOOF'));
  assert.ok(output.includes('Local server ready'));
  assert.ok(output.includes('Open in your browser:\n  ' + url));
  assert.ok(!output.includes('\x1b'));
  const response = await fetch(url);
  assert.equal(response.status, 200);
  assert.match(await response.text(), /Local server ready/);
  assert.equal((await fetch(url, { method: 'HEAD' })).status, 200);
  assert.equal((await fetch(url, { method: 'POST' })).status, 405);
  assert.equal((await fetch(new URL('/missing', url))).status, 404);
});
