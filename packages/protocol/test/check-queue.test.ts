import { describe, expect, it } from 'vitest';
import { checkCapacity, CheckQueueRequest, CheckQueueReply, fitsCheck } from '../src/check-queue.js';
import { parseNodeMessage, parseServerMessage } from '../src/index.js';

describe('check admission measured CPU budget', () => {
  it.each([[10, 0, 2], [10, 6, 1], [10, 40, 1], [1, 0, 1], [20, 0, 4]])('admits %i CPUs at load %i as %i checks', (cpus, load, expected) => {
    expect(checkCapacity(cpus, load)).toBe(expected);
  });
  /* #2271: the agents' own load left two of eight cores free, and no part started for hours though nothing ran. */
  it('takes one check on a machine that runs none, however loaded it is, and no second one beside it', () => {
    expect(fitsCheck(8, 5.6, [], 5)).toBe(true);
    expect(fitsCheck(8, 5.6, [5], 5)).toBe(false);
    expect(fitsCheck(8, 5.6, [5], 0)).toBe(false);
  });
  it('takes a check of more cores than the machine has when nothing runs, and none beside it', () => {
    expect(fitsCheck(8, 0, [], 12)).toBe(true);
    expect(fitsCheck(8, 0, [12], 1)).toBe(false);
  });
  it('rejects forged identities and impossible queue positions at the boundary', () => {
    expect(CheckQueueRequest.safeParse({ type: 'check.acquire', id: '../other', label: 'check' }).success).toBe(false);
    expect(CheckQueueReply.safeParse({ type: 'check.state', id: '10000000-0000-4000-8000-000000000001', state: 'queued', position: 0 }).success).toBe(false);
  });
  it('carries queue requests and position replies through the node connection parser', () => {
    const request = { type: 'check.acquire', id: '10000000-0000-4000-8000-000000000001', label: 'checks' };
    const reply = { type: 'check.state', id: request.id, state: 'queued', position: 2 };
    expect(parseNodeMessage(JSON.stringify(request))).toEqual(request);
    expect(parseServerMessage(JSON.stringify(reply))).toEqual(reply);
  });
  it('carries optional check snapshots outside the machine load and tolerates older or invalid reports', () => {
    const load = { cpus: 1, load: 0, memFree: 1, memTotal: 2, tests: 0, jobs: 0 };
    const checkLeases = { sequence: 1, ids: ['10000000-0000-4000-8000-000000000001'] };
    const hello = { type: 'hello', version: '0.34.0', loggedIn: true, running: [], load, checkLeases };
    const reporting = { type: 'load', ...load };
    expect(parseNodeMessage(JSON.stringify(hello))).toMatchObject({ load, checkLeases });
    expect(parseNodeMessage(JSON.stringify({ ...reporting, checkLeases }))).toEqual({ ...reporting, checkLeases });
    expect(parseNodeMessage(JSON.stringify(reporting))).toEqual(reporting);
    expect(parseNodeMessage(JSON.stringify({ ...reporting, checkLeases: { ...checkLeases, ids: ['invalid'] } }))).toEqual(reporting);
  });
});
