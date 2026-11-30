import { chmodSync, closeSync, existsSync, mkdirSync, openSync, readdirSync, readSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { KEPT_LOGS, KEPT_PART_BYTES, type KeptLogAsk, type KeptLogs } from '@hornhoof/protocol';
import { maskedNodeLog } from './node-log.js';

/* The tail of the log of a container of this node's that the updater replaced, which Docker would lose with the container
   (#2298). The node keeps it in a folder of its own volume that root alone opens, masked as its live log is, and gives
   it to the logs tool on Hornhoof's ask. At most KEPT_LOGS of them, none older than KEPT_LOG_MS. Every call is given its
   time. */
export const KEPT_LOG_BYTES = 10 * 1024 * 1024;
export const KEPT_LOG_MS = 7 * 24 * 3_600_000;

const CONTAINER = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$/;
const FILE = /^(\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}\.\d{3}Z)_([A-Za-z0-9][A-Za-z0-9_.-]{0,127})\.log$/;

export type KeptLog = { at: string; container: string; size: number; file: string };
export type KeptPart = { at: string; container: string; size: number; from: number; text: string; count: number };

/* A time in a file name, which holds no colon. */
const stamp = (now: number) => new Date(now).toISOString().replace(/:/g, '-');
const timeOf = (word: string) => new Date(Date.parse(word.replace(/T(\d{2})-(\d{2})-(\d{2})/, 'T$1:$2:$3')));

/* The byte where the first whole line at or after start (above 0) begins, or the first whole character there when no line
   ends later. Past the end a byte reads as undefined, which no character continues. */
function lineStart(bytes: Buffer, start: number): number {
  if (bytes[start - 1] === 0x0a) return start;
  const end = bytes.indexOf(0x0a, start);
  if (end >= 0) return end + 1;
  while ((bytes[start]! & 0xc0) === 0x80) start++;
  return start;
}

/* The last max bytes of a text, from the start of a line. */
function lastBytes(text: string, max: number): string {
  const bytes = Buffer.from(text, 'utf8');
  return bytes.length <= max ? text : bytes.subarray(lineStart(bytes, bytes.length - max)).toString('utf8');
}

/* Keeps a container's log in folder and lets the oldest go; the file it wrote. */
export function keepLog(folder: string, { container, text, secrets, now }: { container: string; text: string; secrets: string[]; now: number }): string {
  if (!CONTAINER.test(container)) throw new Error(`Not a container's name: ${JSON.stringify(container.slice(0, 40))}.`);
  mkdirSync(folder, { recursive: true, mode: 0o700 });
  chmodSync(folder, 0o700);
  const file = join(folder, `${stamp(now)}_${container}.log`);
  const pending = `${file}.part`;
  writeFileSync(pending, lastBytes(maskedNodeLog(text, secrets), KEPT_LOG_BYTES), { mode: 0o600 });
  chmodSync(pending, 0o600);
  renameSync(pending, file);
  pruneKeptLogs(folder, now);
  return file;
}

function listed(folder: string): KeptLog[] {
  if (!existsSync(folder)) return [];
  return readdirSync(folder)
    .flatMap(name => {
      const found = FILE.exec(name);
      return found ? [{ at: timeOf(found[1]!).toISOString(), container: found[2]!, size: statSync(join(folder, name)).size, file: join(folder, name) }] : [];
    })
    .sort((x, y) => y.at.localeCompare(x.at));
}

/* Lets go of the logs older than KEPT_LOG_MS, and of all but the newest KEPT_LOGS. */
export function pruneKeptLogs(folder: string, now: number): void {
  listed(folder).forEach((log, i) => {
    if (i >= KEPT_LOGS || now - Date.parse(log.at) > KEPT_LOG_MS) rmSync(log.file, { force: true });
  });
}

/* The logs kept now, newest first. */
export function keptLogs(folder: string, now: number): KeptLog[] {
  pruneKeptLogs(folder, now);
  return listed(folder);
}

function readBytes(file: string, start: number, end: number): Buffer {
  const bytes = Buffer.alloc(end - start);
  const fd = openSync(file, 'r');
  try {
    readSync(fd, bytes, 0, bytes.length, start);
  } finally {
    closeSync(fd);
  }
  return bytes;
}

/* The part of the kept log index (1 the newest) that ends before the byte before, or at its end: whole lines, at most max
   bytes. from: where it begins, for the part before it. Null when there is no such log. */
export function keptLogPart(folder: string, { index, before, max = KEPT_PART_BYTES, now }: { index: number; before?: number; max?: number; now: number }): KeptPart | null {
  const logs = keptLogs(folder, now);
  const log = logs[index - 1];
  if (!log) return null;
  const end = Math.min(before ?? log.size, log.size);
  const start = Math.max(0, end - max);
  /* From the byte before, which says whether the part begins a line. */
  const read = Math.max(0, start - 1);
  const bytes = readBytes(log.file, read, end);
  const skip = start > 0 ? lineStart(bytes, 1) : 0;
  const text = bytes.subarray(skip).toString('utf8').replace(/\n$/, '');
  return { at: log.at, container: log.container, size: log.size, from: read + skip, text, count: logs.length };
}

/* What the node answers Hornhoof's ask for a log it kept: how many it keeps, and the part asked for. */
export function keptLogAnswer(folder: string, ask: KeptLogAsk, now: number): KeptLogs {
  const part = keptLogPart(folder, { ...ask, now });
  return { count: part?.count ?? keptLogs(folder, now).length, log: part ? { at: part.at, container: part.container, size: part.size, from: part.from, text: part.text } : null };
}
