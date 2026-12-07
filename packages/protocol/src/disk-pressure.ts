import { z } from 'zod';

const Percent = z.number().min(0).max(100);

export const IoPressureWindow = z.object({
  avg10: Percent,
  avg60: Percent,
  avg300: Percent.optional(),
});
export type IoPressureWindow = z.infer<typeof IoPressureWindow>;

export const IoPressure = z.discriminatedUnion('state', [
  z.object({ state: z.literal('measured'), some: IoPressureWindow, full: IoPressureWindow }),
  z.object({ state: z.literal('unavailable') }),
]);
export type IoPressure = z.infer<typeof IoPressure>;

export const DiskTemp = z.discriminatedUnion('state', [
  z.object({
    state: z.literal('measured'),
    celsius: z.number().min(-50).max(250),
    maxCelsius: z.number().gt(0).max(200).nullable(),
    critCelsius: z.number().gt(0).max(250).nullable(),
  }),
  z.object({ state: z.literal('unavailable') }),
]);
export type DiskTemp = z.infer<typeof DiskTemp>;

export const TurnThrottle = z.object({
  baseCeiling: z.number().int().min(1),
  since: z.iso.datetime(),
  ioFullPct: Percent.nullable(),
  ioSomePct: Percent.nullable(),
  tempCelsius: z.number().min(-50).max(250).nullable(),
  tempLimitCelsius: z.number().gt(0).max(250).nullable(),
});
export type TurnThrottle = z.infer<typeof TurnThrottle>;

export const IO_FULL_WARN_PCT = 20;
export const IO_FULL_HIGH_PCT = 50;
export const IO_FULL_CLEAR_PCT = 12;
export const IO_SOME_WARN_PCT = 50;
export const IO_SOME_HIGH_PCT = 80;
export const IO_SOME_CLEAR_PCT = 35;
export const DISK_TEMP_DEFAULT_HIGH_C = 82;
export const DISK_TEMP_CRIT_MARGIN_C = 2;
export const DISK_TEMP_WARN_MARGIN_C = 7;
export const DISK_TEMP_CLEAR_MARGIN_C = 3;
export const DISK_PRESSURE_HOLD_MS = 60_000;

export type PressureState = {
  since: string;
  ceiling: number;
  clearSince: number | null;
  ioFullPct: number | null;
  ioSomePct: number | null;
  tempCelsius: number | null;
  tempLimitCelsius: number | null;
};

export type PressureInput = {
  ioPressure?: IoPressure;
  diskTemp?: DiskTemp;
};

export type PressureStep = {
  ceiling: number;
  throttle: TurnThrottle | null;
  state: PressureState | null;
};

type MeasuredIo = Extract<IoPressure, { state: 'measured' }>;
type MeasuredTemp = Extract<DiskTemp, { state: 'measured' }>;

const ramp = (value: number, warn: number, high: number): number =>
  value <= warn ? 0 : Math.min(1, (value - warn) / (high - warn));

/* The IO figure a reduction names: the avg60 of the line (full or some) that stands further along its own threshold, full on
   a tie, so the card and Operations never give a figure below every threshold as the reason. */
export function ioDrivingFigure(throttle: Pick<TurnThrottle, 'ioFullPct' | 'ioSomePct'>): { line: 'full' | 'some'; pct: number } | null {
  if (throttle.ioFullPct === null) return null;
  const some = throttle.ioSomePct;
  if (some !== null && some / IO_SOME_WARN_PCT > throttle.ioFullPct / IO_FULL_WARN_PCT) return { line: 'some', pct: some };
  return { line: 'full', pct: throttle.ioFullPct };
}

export function diskTempLimits(temp: Pick<MeasuredTemp, 'maxCelsius' | 'critCelsius'>): { warn: number; high: number; clear: number } {
  const high = temp.maxCelsius ?? (temp.critCelsius !== null ? temp.critCelsius - DISK_TEMP_CRIT_MARGIN_C : DISK_TEMP_DEFAULT_HIGH_C);
  const warn = high - DISK_TEMP_WARN_MARGIN_C;
  return { warn, high, clear: warn - DISK_TEMP_CLEAR_MARGIN_C };
}

export const ioSeverity = (io: IoPressure | undefined): number =>
  !io || io.state !== 'measured'
    ? 0
    : Math.max(ramp(io.full.avg60, IO_FULL_WARN_PCT, IO_FULL_HIGH_PCT), ramp(io.some.avg60, IO_SOME_WARN_PCT, IO_SOME_HIGH_PCT));

export const diskTempSeverity = (temp: DiskTemp | undefined): number =>
  !temp || temp.state !== 'measured' ? 0 : ramp(temp.celsius, diskTempLimits(temp).warn, diskTempLimits(temp).high);

const isIoCalm = (io: IoPressure | undefined): io is undefined | { state: 'unavailable' } | MeasuredIo =>
  !io ||
  io.state !== 'measured' ||
  (io.full.avg60 <= IO_FULL_CLEAR_PCT && io.full.avg10 <= IO_FULL_CLEAR_PCT && io.some.avg60 <= IO_SOME_CLEAR_PCT);

const isTempCalm = (temp: DiskTemp | undefined): boolean =>
  !temp || temp.state !== 'measured' || temp.celsius <= diskTempLimits(temp).clear;

const targetCeiling = (base: number, severity: number): number =>
  Math.max(1, Math.min(base - 1, 1 + Math.floor((base - 1) * (1 - severity))));

function ioCauseOf(io: IoPressure | undefined, prev: PressureState | null, sIo: number) {
  if (!io || io.state !== 'measured') return { ioFullPct: null, ioSomePct: null };
  const held = prev !== null && prev.ioFullPct !== null && !isIoCalm(io);
  return sIo > 0 || held ? { ioFullPct: io.full.avg60, ioSomePct: io.some.avg60 } : { ioFullPct: null, ioSomePct: null };
}

function tempCauseOf(temp: DiskTemp | undefined, prev: PressureState | null, sTemp: number) {
  if (!temp || temp.state !== 'measured') return { tempCelsius: null, tempLimitCelsius: null };
  const held = prev !== null && prev.tempCelsius !== null && !isTempCalm(temp);
  return sTemp > 0 || held
    ? { tempCelsius: temp.celsius, tempLimitCelsius: diskTempLimits(temp).high }
    : { tempCelsius: null, tempLimitCelsius: null };
}

function activeReasons(input: PressureInput, prev: PressureState | null, sIo: number, sTemp: number) {
  const ioCause = ioCauseOf(input.ioPressure, prev, sIo);
  const tempCause = tempCauseOf(input.diskTemp, prev, sTemp);
  if (ioCause.ioFullPct !== null || tempCause.tempCelsius !== null || !prev) return { ...ioCause, ...tempCause };
  return { ioFullPct: prev.ioFullPct, ioSomePct: prev.ioSomePct, tempCelsius: prev.tempCelsius, tempLimitCelsius: prev.tempLimitCelsius };
}

/* Worse load drops the ceiling at once; lighter load that still crosses a threshold keeps the lowest ceiling of the episode.
   It rises only in stepSettling, after 60 s of calm, so queued turns let in early cannot bring the pressure straight back. */
function stepActive(base: number, raw: number, prev: PressureState | null, reasons: ReturnType<typeof activeReasons>, nowMs: number): PressureStep {
  const since = prev?.since ?? new Date(nowMs).toISOString();
  const ceiling = prev ? Math.min(prev.ceiling, raw) : raw;
  const state: PressureState = { since, ceiling, clearSince: null, ...reasons };
  return { ceiling, throttle: { baseCeiling: base, since, ...reasons }, state };
}

function stepSettling(base: number, input: PressureInput, prev: PressureState, reasons: ReturnType<typeof activeReasons>, nowMs: number): PressureStep {
  const ceiling = Math.max(1, Math.min(prev.ceiling, base - 1));
  const calm = isIoCalm(input.ioPressure) && isTempCalm(input.diskTemp);
  if (!calm) {
    const state: PressureState = { ...prev, ceiling, clearSince: null, ...reasons };
    return { ceiling, throttle: { baseCeiling: base, since: prev.since, ...reasons }, state };
  }
  const clearSince = prev.clearSince ?? nowMs;
  if (nowMs - clearSince >= DISK_PRESSURE_HOLD_MS) return { ceiling: base, throttle: null, state: null };
  const state: PressureState = { ...prev, ceiling, clearSince, ...reasons };
  return { ceiling, throttle: { baseCeiling: base, since: prev.since, ...reasons }, state };
}

export function stepTurnThrottle(
  baseCeiling: number,
  input: PressureInput,
  prev: PressureState | null,
  nowMs: number,
): PressureStep {
  const base = Math.max(1, baseCeiling);
  if (base <= 1) return { ceiling: 1, throttle: null, state: null };
  const sIo = ioSeverity(input.ioPressure);
  const sTemp = diskTempSeverity(input.diskTemp);
  const severity = Math.max(sIo, sTemp);
  if (severity <= 0 && !prev) return { ceiling: base, throttle: null, state: null };
  const reasons = activeReasons(input, prev, sIo, sTemp);
  if (severity > 0) return stepActive(base, targetCeiling(base, severity), prev, reasons, nowMs);
  return stepSettling(base, input, prev!, reasons, nowMs);
}
