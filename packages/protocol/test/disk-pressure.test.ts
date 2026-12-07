import { describe, expect, it } from 'vitest';
import {
  DISK_PRESSURE_HOLD_MS,
  ioDrivingFigure,
  parseNodeMessage,
  stepTurnThrottle,
  type DiskTemp,
  type IoPressure,
} from '../src/index.js';

const T0 = Date.parse('2026-11-15T12:00:00.000Z');

const io = (full60: number, some60 = full60, full10 = full60): IoPressure => ({
  state: 'measured',
  some: { avg10: some60, avg60: some60, avg300: some60 },
  full: { avg10: full10, avg60: full60, avg300: full60 },
});

const temp = (
  celsius: number,
  maxCelsius: number | null = 83.5,
  critCelsius: number | null = 86.5,
): DiskTemp => ({
  state: 'measured',
  celsius,
  maxCelsius,
  critCelsius,
});

describe('disk IO pressure and temperature turn ceiling', () => {
  it('parses measured and unavailable disk pressure and temperature on load reports, dropping malformed subfields', () => {
    const base = { type: 'load', cpus: 8, load: 1.5, memFree: 1024, memTotal: 2048, tests: 0, jobs: 1 };
    const measured = parseNodeMessage(
      JSON.stringify({
        ...base,
        ioPressure: io(18.5, 24.2, 12.1),
        diskTemp: temp(68.4, 83.5, 86.5),
      }),
    );
    expect(measured).toMatchObject({
      ioPressure: { state: 'measured', full: { avg10: 12.1, avg60: 18.5 } },
      diskTemp: { state: 'measured', celsius: 68.4, maxCelsius: 83.5, critCelsius: 86.5 },
    });

    const mac = parseNodeMessage(
      JSON.stringify({
        ...base,
        ioPressure: { state: 'unavailable' },
        diskTemp: { state: 'unavailable' },
      }),
    );
    expect(mac).toMatchObject({
      ioPressure: { state: 'unavailable' },
      diskTemp: { state: 'unavailable' },
    });

    const malformed = parseNodeMessage(
      JSON.stringify({ ...base, ioPressure: { state: 'measured', full: 'bad' }, diskTemp: { state: 'other' } }),
    );
    expect(malformed).toEqual(base);
  });

  it('keeps the full base ceiling when sensors are unavailable or just below the warning thresholds', () => {
    expect(
      stepTurnThrottle(9, { ioPressure: { state: 'unavailable' }, diskTemp: { state: 'unavailable' } }, null, T0),
    ).toEqual({ ceiling: 9, throttle: null, state: null });

    /* With max 83.5 C, tempWarn is 76.5 C; at 76.4 C and full avg60 20 %, the ceiling stays at base. */
    expect(stepTurnThrottle(26, { ioPressure: io(20, 50), diskTemp: temp(76.4, 83.5, 86.5) }, null, T0)).toEqual({
      ceiling: 26,
      throttle: null,
      state: null,
    });

    /* Without hardware limits, tempHigh defaults to 82 C and tempWarn to 75 C. */
    expect(stepTurnThrottle(9, { ioPressure: io(10), diskTemp: temp(75, null, null) }, null, T0)).toEqual({
      ceiling: 9,
      throttle: null,
      state: null,
    });
  });

  it('lowers the ceiling to 1 under heavy IO stall and overheating, never dropping below 1', () => {
    const step = stepTurnThrottle(
      26,
      { ioPressure: io(54, 68), diskTemp: temp(81.4, 83.5, 86.5) },
      null,
      T0,
    );
    expect(step.ceiling).toBe(1);
    expect(step.throttle).toEqual({
      baseCeiling: 26,
      since: '2026-11-15T12:00:00.000Z',
      ioFullPct: 54,
      ioSomePct: 68,
      tempCelsius: 81.4,
      tempLimitCelsius: 83.5,
    });

    expect(stepTurnThrottle(1, { ioPressure: io(80, 90), diskTemp: temp(90, 83.5, 86.5) }, null, T0)).toEqual({
      ceiling: 1,
      throttle: null,
      state: null,
    });
  });

  it('scales the ceiling linearly from hardware max or crit thresholds and from default thresholds when absent', () => {
    /* Only disk hot: 81.4 C against warn 76.5 C and high 83.5 C (severity 0.7) lowers 9 -> 3 and 26 -> 8. */
    const hotNine = stepTurnThrottle(9, { ioPressure: io(4, 8), diskTemp: temp(81.4, 83.5, 86.5) }, null, T0);
    expect(hotNine.ceiling).toBe(3);
    expect(hotNine.throttle).toMatchObject({
      baseCeiling: 9,
      ioFullPct: null,
      tempCelsius: 81.4,
      tempLimitCelsius: 83.5,
    });

    const hotLarge = stepTurnThrottle(26, { ioPressure: io(4, 8), diskTemp: temp(81.4, 83.5, 86.5) }, null, T0);
    expect(hotLarge.ceiling).toBe(8);

    /* Only crit present (85 C -> high 83 C, warn 76 C): 79.5 C is halfway -> 9 lowers to 5. */
    const fromCrit = stepTurnThrottle(9, { diskTemp: temp(79.5, null, 85) }, null, T0);
    expect(fromCrit.ceiling).toBe(5);
    expect(fromCrit.throttle?.tempLimitCelsius).toBe(83);

    /* Default limits (75..82 C): 78.5 C is halfway -> 9 lowers to 5; some avg60 > 50 % also reduces when full is low. */
    expect(stepTurnThrottle(9, { diskTemp: temp(78.5, null, null) }, null, T0).ceiling).toBe(5);
    expect(stepTurnThrottle(9, { ioPressure: io(10, 65) }, null, T0).ceiling).toBe(5);
  });

  it('drops immediately on worse pressure, holds through the deadband, and restores only after 60 s calm', () => {
    /* T0: moderate IO stall (full 35 % -> halfway -> ceiling 5 of 9). */
    const s1 = stepTurnThrottle(9, { ioPressure: io(35, 40), diskTemp: temp(70) }, null, T0);
    expect(s1.ceiling).toBe(5);
    const since = s1.throttle!.since;

    /* T0 + 20 s: severe stall (full 54 %) drops immediately to 1 within the same episode. */
    const s2 = stepTurnThrottle(9, { ioPressure: io(54, 68), diskTemp: temp(81.4) }, s1.state, T0 + 20_000);
    expect(s2.ceiling).toBe(1);
    expect(s2.throttle?.since).toBe(since);

    /* T0 + 40 s: pressure eases to 35 % (target 5) but still crosses its threshold, so the ceiling stays at 1, past 60 s too. */
    const s3 = stepTurnThrottle(9, { ioPressure: io(35, 40), diskTemp: temp(70) }, s2.state, T0 + 40_000);
    expect(s3.ceiling).toBe(1);
    const s4 = stepTurnThrottle(9, { ioPressure: io(35, 40), diskTemp: temp(70) }, s3.state, T0 + 40_000 + DISK_PRESSURE_HOLD_MS);
    expect(s4.ceiling).toBe(1);
    expect(s4.throttle?.since).toBe(since);

    /* Deadband: full 16 % (<= 20 % warn, but > 12 % clear) keeps the episode and ceiling held, resetting calm timer. */
    const s5 = stepTurnThrottle(9, { ioPressure: io(16, 20), diskTemp: temp(74.5) }, s4.state, T0 + 120_000);
    expect(s5.ceiling).toBe(1);
    expect(s5.state?.clearSince).toBeNull();

    /* Calm: full <= 12 % (and avg10 <= 12 %, some <= 35 %) and temp <= 73.5 C starts the 60 s hold, then restores 9. */
    const s6 = stepTurnThrottle(9, { ioPressure: io(8, 15, 6), diskTemp: temp(71) }, s5.state, T0 + 140_000);
    expect(s6.ceiling).toBe(1);
    expect(s6.throttle?.since).toBe(since);
    expect(s6.state?.clearSince).toBe(T0 + 140_000);

    /* Any non-calm reading during the hold (full.avg10 > 12 % or some.avg60 > 35 %) clears clearSince so calm must restart. */
    const burstAvg10 = stepTurnThrottle(9, { ioPressure: io(8, 15, 13), diskTemp: temp(71) }, s6.state, T0 + 170_000);
    expect(burstAvg10.ceiling).toBe(1);
    expect(burstAvg10.state?.clearSince).toBeNull();
    const calmAgain = stepTurnThrottle(9, { ioPressure: io(8, 15, 6), diskTemp: temp(71) }, burstAvg10.state, T0 + 180_000);
    const burstSome60 = stepTurnThrottle(9, { ioPressure: io(8, 36, 6), diskTemp: temp(71) }, calmAgain.state, T0 + 190_000);
    expect(burstSome60.ceiling).toBe(1);
    expect(burstSome60.state?.clearSince).toBeNull();

    const s6b = stepTurnThrottle(9, { ioPressure: io(8, 15, 6), diskTemp: temp(71) }, burstSome60.state, T0 + 200_000);
    expect(s6b.ceiling).toBe(1);

    const s7 = stepTurnThrottle(
      9,
      { ioPressure: io(8, 15, 6), diskTemp: temp(71) },
      s6b.state,
      T0 + 200_000 + DISK_PRESSURE_HOLD_MS - 1,
    );
    expect(s7.ceiling).toBe(1);

    const s8 = stepTurnThrottle(
      9,
      { ioPressure: io(8, 15, 6), diskTemp: temp(71) },
      s7.state,
      T0 + 200_000 + DISK_PRESSURE_HOLD_MS,
    );
    expect(s8).toEqual({ ceiling: 9, throttle: null, state: null });
  });
  it('keeps the lowest ceiling while pressure stays between its threshold and its peak, so let-in turns cannot make it flap', () => {
    /* Base 33: full 56 % drops it to 1; full 30 % for two minutes (target 22) keeps 1; it rises only after 60 s of calm. */
    let step = stepTurnThrottle(33, { ioPressure: io(56, 66) }, null, T0);
    expect(step.ceiling).toBe(1);
    for (let at = 20_000; at <= 140_000; at += 20_000) {
      step = stepTurnThrottle(33, { ioPressure: io(30, 45) }, step.state, T0 + at);
      expect(step.ceiling, `+${at / 1000} s at full 30 %`).toBe(1);
    }
    step = stepTurnThrottle(33, { ioPressure: io(8, 15, 6) }, step.state, T0 + 160_000);
    expect(step.ceiling).toBe(1);
    step = stepTurnThrottle(33, { ioPressure: io(8, 15, 6) }, step.state, T0 + 160_000 + DISK_PRESSURE_HOLD_MS);
    expect(step).toEqual({ ceiling: 33, throttle: null, state: null });
  });

  it('names the IO line that crossed its threshold: some where only some lowered the ceiling, full otherwise', () => {
    expect(ioDrivingFigure({ ioFullPct: 10, ioSomePct: 65 })).toEqual({ line: 'some', pct: 65 });
    expect(ioDrivingFigure({ ioFullPct: 20, ioSomePct: 50 })).toEqual({ line: 'full', pct: 20 });
    expect(ioDrivingFigure({ ioFullPct: 54, ioSomePct: 68 })).toEqual({ line: 'full', pct: 54 });
    expect(ioDrivingFigure({ ioFullPct: 30, ioSomePct: null })).toEqual({ line: 'full', pct: 30 });
    expect(ioDrivingFigure({ ioFullPct: null, ioSomePct: null })).toBeNull();
  });
});
