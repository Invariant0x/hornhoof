import { readdirSync } from 'node:fs';
import { diskTempSeverity, type DiskTemp, type IoPressure, type IoPressureWindow } from '@hornhoof/protocol';

export type ReadText = (path: string) => string | null;
export type ListDir = (path: string) => string[];

const UNAVAILABLE_IO: IoPressure = { state: 'unavailable' };
const UNAVAILABLE_TEMP: DiskTemp = { state: 'unavailable' };

export const readEntries = (path: string): string[] => {
  try {
    return readdirSync(path);
  } catch {
    return [];
  }
};

function pressurePercent(line: string, key: string): number | null {
  const match = new RegExp(`\\b${key}=(\\d+(?:\\.\\d+)?)\\b`).exec(line);
  if (!match) return null;
  const value = Number(match[1]);
  return Number.isFinite(value) && value >= 0 && value <= 100 ? value : null;
}

function parsePressureLine(raw: string, kind: 'some' | 'full'): IoPressureWindow | null {
  const line = new RegExp(`^${kind}\\s+(.+)$`, 'm').exec(raw)?.[1];
  if (!line) return null;
  const avg10 = pressurePercent(line, 'avg10');
  const avg60 = pressurePercent(line, 'avg60');
  if (avg10 === null || avg60 === null) return null;
  const avg300 = pressurePercent(line, 'avg300');
  return { avg10, avg60, ...(avg300 === null ? {} : { avg300 }) };
}

/* Linux PSI (/proc/pressure/io) reports the share of recent time tasks waited on disk I/O; systems without PSI report unavailable. */
export function readIoPressure(read: ReadText): IoPressure {
  const raw = read('/proc/pressure/io');
  if (!raw) return UNAVAILABLE_IO;
  const some = parsePressureLine(raw, 'some');
  const full = parsePressureLine(raw, 'full');
  return some && full ? { state: 'measured', some, full } : UNAVAILABLE_IO;
}

function millidegrees(text: string | null): number | null {
  if (!text || !/^-?\d+\s*$/.test(text)) return null;
  const value = Math.round((Number(text.trim()) / 1000) * 100) / 100;
  return Number.isFinite(value) ? value : null;
}

const validReading = (c: number | null): number | null => (c !== null && c >= -40 && c <= 200 ? c : null);
const validLimit = (c: number | null): number | null => (c !== null && c > 0 && c <= 150 ? c : null);

type MeasuredTemp = Extract<DiskTemp, { state: 'measured' }>;

function hwmonDirs(list: ListDir, controller: string): string[] {
  const base = `/sys/class/nvme/${controller}`;
  const direct = list(base).filter(name => /^hwmon\d+$/.test(name)).sort().map(name => `${base}/${name}`);
  if (direct.length) return direct;
  return list(`${base}/device`).filter(name => /^hwmon\d+$/.test(name)).sort().map(name => `${base}/device/${name}`);
}

function sensorCandidate(read: ReadText, dir: string, index: number): MeasuredTemp | null {
  const celsius = validReading(millidegrees(read(`${dir}/temp${index}_input`)));
  if (celsius === null) return null;
  const maxCelsius = validLimit(millidegrees(read(`${dir}/temp${index}_max`)));
  const critCelsius = validLimit(millidegrees(read(`${dir}/temp${index}_crit`)));
  if (index > 1 && maxCelsius === null && critCelsius === null) return null;
  return { state: 'measured', celsius, maxCelsius, critCelsius };
}

function hotterSensor(best: MeasuredTemp | null, next: MeasuredTemp): MeasuredTemp {
  if (!best) return next;
  const bestScore = diskTempSeverity(best);
  const nextScore = diskTempSeverity(next);
  if (nextScore !== bestScore) return nextScore > bestScore ? next : best;
  return next.celsius > best.celsius ? next : best;
}

function sensorIndices(list: ListDir, dir: string): number[] {
  return list(dir)
    .flatMap(name => {
      const match = /^temp(\d+)_input$/.exec(name);
      return match ? [Number(match[1])] : [];
    })
    .sort((a, b) => a - b);
}

/* NVMe composite and calibrated secondary sensors under /sys/class/nvme/nvme* /hwmon* without elevated privileges. */
export function readDiskTemp(read: ReadText, list: ListDir): DiskTemp {
  const controllers = list('/sys/class/nvme').filter(name => /^nvme\d+$/.test(name)).sort();
  let chosen: MeasuredTemp | null = null;
  for (const controller of controllers) {
    for (const dir of hwmonDirs(list, controller)) {
      for (const index of sensorIndices(list, dir)) {
        const candidate = sensorCandidate(read, dir, index);
        if (candidate) chosen = hotterSensor(chosen, candidate);
      }
    }
  }
  return chosen ?? UNAVAILABLE_TEMP;
}
