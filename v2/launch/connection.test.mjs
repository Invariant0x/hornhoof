import test from 'node:test';
import assert from 'node:assert/strict';
import {companyAddress} from './ui/connection.js';

test('invitation links carry exactly one usable token', t => {
  globalThis.location = new URL('http://127.0.0.1:18472/');
  t.after(() => { delete globalThis.location; });
  const company = 'https://team.example/';
  const invite = company + 'invite/';
  assert.equal(companyAddress('team.example',false),company);
  for (const token of ['ABC432ab','test-token_1/','v1.demo~2']) {
    assert.equal(companyAddress(invite+token,true),invite+token);
  }
  for (const token of ['', 'a/b', 'a%2Fb', 'a%5Cb', 'a%20b', 'a%00', '%', 'bad:token']) {
    assert.equal(companyAddress(invite+token,true),null,'invalid invite token '+token);
  }
});
