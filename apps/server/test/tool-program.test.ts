import { expect, it, vi } from 'vitest';
import { runToolProgram } from '../src/modules/tools/program.js';

const signal = new AbortController().signal;

it('keeps the guest separate from the host and from the next program', async () => {
  const call = vi.fn(async () => ({}));
  expect(await runToolProgram('globalThis.note = 1; return [typeof process, typeof require, typeof fetch];', call, signal)).toBe('["undefined","undefined","undefined"]');
  expect(await runToolProgram('return typeof note;', call, signal)).toBe('"undefined"');
  expect(call).not.toHaveBeenCalled();
});

it('bounds host calls, CPU time and the returned JSON', async () => {
  const call = vi.fn(async () => 1);
  await expect(runToolProgram("for (let i = 0; i < 17; i++) call('tasks'); return 0;", call, signal)).rejects.toThrow();
  expect(call).toHaveBeenCalledTimes(16);
  await expect(runToolProgram('while (true) {}', call, signal)).rejects.toThrow();
  await expect(runToolProgram("return 'a'.repeat(70_000);", call, signal)).rejects.toThrow('smaller result');
});

it('honors cancellation before another operation starts', async () => {
  const stop = new AbortController();
  const call = vi.fn(async () => { stop.abort(); return 1; });
  await expect(runToolProgram("call('tasks'); return call('tasks');", call, stop.signal)).rejects.toThrow();
  expect(call).toHaveBeenCalledTimes(1);
});

it('releases a cancelled program while its pending tool response is delayed', async () => {
  const stop = new AbortController();
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  const call = vi.fn(async () => { stop.abort(); await pending; return 1; });
  try {
    await expect(runToolProgram("return call('tasks');", call, stop.signal)).rejects.toThrow();
    expect(call).toHaveBeenCalledTimes(1);
  } finally { release(); }
}, 1500);
