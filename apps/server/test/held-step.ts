import { open } from 'node:fs/promises';
import { devNull } from 'node:os';
import { vi } from 'vitest';

type Step = (...args: unknown[]) => Promise<unknown>;

/* A step a test holds: reached once something asks for it, passed once the test lets it go. */
export function heldStep() {
  let reach!: () => void;
  let release!: () => void;
  const reached = new Promise<void>(resolve => (reach = resolve));
  const free = new Promise<void>(resolve => (release = resolve));
  return { reached, release, pass: (): Promise<void> => (reach(), free) };
}

/* What every file node has open does its steps with. */
export async function fileSteps(): Promise<Record<'writeFile' | 'sync', Step>> {
  const file = await open(devNull);
  await file.close();
  return Object.getPrototypeOf(file) as Record<'writeFile' | 'sync', Step>;
}

/* Holds the next such step of any open file, which stays under way until the test lets it go. Restore the mocks after. */
export async function holdFileStep(name: 'writeFile' | 'sync') {
  const steps = await fileSteps();
  const held = heldStep();
  const real = steps[name];
  vi.spyOn(steps, name).mockImplementationOnce(async function (this: unknown, ...args: unknown[]) {
    await held.pass();
    return real.apply(this, args);
  });
  return held;
}
