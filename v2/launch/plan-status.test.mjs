import test from 'node:test';
import assert from 'node:assert/strict';
import { connectionState } from './ui/plan-status.js';

const api = { id: 'custom_api', method: 'model' };
const native = { id: 'codex', method: 'device' };
const saved = { connected: [api.id, native.id], ready: [] };

test('an inactive model needs reopening and a native login only confirms sign-in', () => {
  assert.equal(connectionState(api, saved), 'restore');
  assert.equal(connectionState(native, saved), 'signedIn');
  assert.equal(connectionState(api, {...saved, ready:[api.id]}), 'ready');
  assert.equal(connectionState(native, {...saved, ready:[native.id]}), 'ready');
  assert.equal(connectionState(api, {connected:[api.id]}), 'signedIn');
  assert.equal(connectionState(api, {ready:[api.id]}), 'disconnected');
});

test('current connection details win over an old receipt', () => {
  const active = {...saved, ready:[api.id]};
  assert.equal(connectionState(api, {...active, limits:{custom_api:{window:'usage'}}}), 'limited');
  assert.equal(connectionState(api, {pending:[api.id]}), 'pending');
  assert.equal(connectionState(api, {...active, unreadable:[api.id]}), 'unreadable');
  assert.equal(connectionState(api, {...active, activity:{custom_api:{stage:'connecting'}}}), 'connecting');
  assert.equal(connectionState(api, {...active, activity:{custom_api:{stage:'failed'}}}), 'ready');
  assert.equal(connectionState(native, {activity:{codex:{stage:'failed'}}}), 'failed');
  assert.equal(connectionState(native, {}), 'disconnected');
});
