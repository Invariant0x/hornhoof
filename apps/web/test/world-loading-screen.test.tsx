import { render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { bakeBehindScreen, SCREEN_BAKE_SLICE_MS, WorldLoadingScreen, type ScreenBakeEngine, type WorldLoadProgress } from '../src/screens/WorldLoadingScreen';

/* #1947 item 1: the world's loading screen tells honest progress by the real bytes of the pictures and the ground
   pieces baked, step by step (pictures, map, ground), in English and Russian, with no endless spinner. */

const MB = 1024 * 1024;

function show(lang: 'en' | 'ru', progress: WorldLoadProgress) {
  localStorage.setItem('hh-lang', lang);
  return render(
    <LanguageProvider>
      <WorldLoadingScreen progress={progress} />
    </LanguageProvider>,
  );
}

afterEach(() => localStorage.clear());

describe('World loading screen (#1947)', () => {
  it('shows the pictures step with its real bytes, and the steps after it still waiting', () => {
    show('en', { step: 'art', loadedBytes: 3.2 * MB, totalBytes: 17.5 * MB, bakedChunks: 0, totalChunks: 0 });
    const box = screen.getByRole('status');
    expect(within(box).getByRole('heading').textContent).toBe('The world is loading');
    const bars = within(box).getAllByRole('progressbar');
    expect(bars.map(b => b.getAttribute('aria-label'))).toEqual(['Pictures', 'City and map', 'Ground']);
    expect(bars[0]!.getAttribute('aria-valuenow')).toBe(String(Math.round(3.2 * MB)));
    expect(bars[0]!.getAttribute('aria-valuemax')).toBe(String(Math.round(17.5 * MB)));
    expect(bars[0]!.getAttribute('aria-valuetext')).toBe('3.2 of 17.5 MB');
    expect(bars[1]!.getAttribute('aria-valuetext')).toBe('Waiting');
    expect(bars[2]!.getAttribute('aria-valuetext')).toBe('Waiting');
    expect(box.textContent).toContain('3.2 of 17.5 MB');
  });

  it('counts the ground pieces once the pictures and the map are done, in Russian', () => {
    show('ru', { step: 'bake', loadedBytes: 17.5 * MB, totalBytes: 17.5 * MB, bakedChunks: 7, totalChunks: 20 });
    const box = screen.getByRole('status');
    expect(within(box).getByRole('heading').textContent).toBe('Мир загружается');
    const bars = within(box).getAllByRole('progressbar');
    expect(bars.map(b => b.getAttribute('aria-label'))).toEqual(['Картинки', 'Город и карта', 'Земля']);
    expect(bars.map(b => b.getAttribute('aria-valuetext'))).toEqual(['Готово', 'Готово', '7 из 20 участков']);
    expect(bars[2]!.getAttribute('aria-valuenow')).toBe('7');
    expect(bars[2]!.getAttribute('aria-valuemax')).toBe('20');
  });

  it('marks the map step as the one going on while the city is laid out', () => {
    show('en', { step: 'map', loadedBytes: 1 * MB, totalBytes: 1 * MB, bakedChunks: 0, totalChunks: 0 });
    const bars = screen.getAllByRole('progressbar');
    expect(bars.map(b => b.getAttribute('aria-valuetext'))).toEqual(['Done', 'Now', 'Waiting']);
  });
});

/* #2455: behind the loading screen the map is hidden, so it is paused and the ground bakes in slices between tasks, not
   one 12 ms slice per drawn frame: with frames half a second apart on a slow GPU the ground step took 83 s for pieces
   that bake in about 3 s (v7 on 5539e311c). */
function fakeEngine(total: number, perSlice: number) {
  const log: string[] = [];
  let done = 0;
  const engine: ScreenBakeEngine = {
    bakeVisibleStep(budgetMs) {
      log.push(`bake ${budgetMs}`);
      done = Math.min(total, done + perSlice);
      return { done, total };
    },
    flushVisibleBakes: () => void log.push('flush'),
    setPaused: paused => void log.push(paused ? 'pause' : 'resume'),
  };
  return { engine, log };
}

/* Runs the scheduled tasks by hand, one at a time. */
function tasks() {
  const queue: (() => void)[] = [];
  return {
    schedule: (run: () => void) => {
      queue.push(run);
      return () => void queue.splice(queue.indexOf(run), 1);
    },
    next: () => queue.shift()?.(),
    get size() {
      return queue.length;
    },
  };
}

describe('the ground step bakes behind the screen with the hidden map paused (#2455)', () => {
  it('pauses the map, bakes in slices on tasks with progress, then resumes it, bakes the view whole and ends', () => {
    const { engine, log } = fakeEngine(176, 60);
    const q = tasks();
    const progress: string[] = [];
    let ended = 0;
    bakeBehindScreen(engine, { resumePaused: () => false, onProgress: (d, t) => progress.push(`${d}/${t}`), onDone: () => ended++, schedule: q.schedule });
    expect(log).toEqual(['pause']);
    while (q.size > 0) q.next();
    expect(SCREEN_BAKE_SLICE_MS).toBeGreaterThan(12);
    expect(log).toEqual(['pause', `bake ${SCREEN_BAKE_SLICE_MS}`, `bake ${SCREEN_BAKE_SLICE_MS}`, `bake ${SCREEN_BAKE_SLICE_MS}`, 'resume', 'flush']);
    expect(progress).toEqual(['60/176', '120/176']);
    expect(ended).toBe(1);
  });

  it('leaves a map parked behind another tab paused when the ground is baked', () => {
    const { engine, log } = fakeEngine(10, 10);
    const q = tasks();
    bakeBehindScreen(engine, { resumePaused: () => true, onProgress: () => undefined, onDone: () => undefined, schedule: q.schedule });
    q.next();
    expect(log).toEqual(['pause', `bake ${SCREEN_BAKE_SLICE_MS}`, 'pause', 'flush']);
  });

  it('stops for good when the map unmounts mid-bake', () => {
    const { engine, log } = fakeEngine(176, 60);
    const q = tasks();
    let ended = 0;
    const stop = bakeBehindScreen(engine, { resumePaused: () => false, onProgress: () => undefined, onDone: () => ended++, schedule: q.schedule });
    q.next();
    stop();
    while (q.size > 0) q.next();
    expect(log).toEqual(['pause', `bake ${SCREEN_BAKE_SLICE_MS}`]);
    expect(ended).toBe(0);
  });
});
