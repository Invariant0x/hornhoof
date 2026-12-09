import { describe, expect, it, vi } from 'vitest';
import { loadWorkingCopy } from '../src/modules/merge/workbench-load.js';

/* No database listens at port 1: a load that went past the name would fail on its connection, not on the name. */
const SERVER = 'postgres://app@127.0.0.1:1/hornhoof';

describe('the load of a working copy of a merge, the one session past the fence (#2487)', () => {
  it('fills no database but a working copy of a merge, and connects to no other', async () => {
    const work = vi.fn(async () => undefined);
    for (const database of ['hornhoof', 'hornhoof_merge_', `hornhoof_merge_${'a'.repeat(31)}`, `hornhoof_merge_${'a'.repeat(32)}x`, `hornhoof_merge_${'A'.repeat(32)}`, 'hornhoof_before_x']) {
      await expect(loadWorkingCopy(SERVER, database, work), database).rejects.toThrow('This is not a working copy of a merge.');
    }
    expect(work).not.toHaveBeenCalled();
  });

  it('connects to a working copy of a merge by its name', async () => {
    const work = vi.fn(async () => undefined);
    await expect(loadWorkingCopy(SERVER, `hornhoof_merge_${'0a'.repeat(16)}`, work)).rejects.not.toThrow('This is not a working copy of a merge.');
    expect(work).not.toHaveBeenCalled();
  });
});
