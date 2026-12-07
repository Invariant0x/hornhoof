import { existsSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { measured, unavailable, type DiskMeasure } from '@hornhoof/protocol';
import { z } from 'zod';
import { readCapped } from './docker.js';

/* What the updater read of the computer's own disk, through the install folder it mounts, in the machine's shared volume
   hornhoof-disk, which every node of every installation on the machine mounts at /disk (#2374). */
export const HOST_DISK_FILE = 'host-disk.json';
/* Where a node finds the machine's shared volume, unless HORNHOOF_DISK_DIR names another place. */
export const SHARED_DISK_DIR = '/disk';
const MAX_FUTURE_MS = 5 * 60_000;

const FIX = 'update Hornhoof, or run install.sh again';
const NOT_SHARED = `This installation does not mount the machine's shared disk volume hornhoof-disk yet: ${FIX}.`;
const NOT_MEASURED = `The updater has not measured the computer's disk yet, which an updater older than this node does not: ${FIX}.`;
const NOT_READ = "The updater's measure of the computer's disk could not be read; it comes again with its next look.";

const Bytes = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const Said = z.union([
  z.object({ at: z.iso.datetime(), total: Bytes.min(1), free: Bytes }),
  z.object({ at: z.iso.datetime(), why: z.string().min(1).max(300) }),
]);

/* The shared volume's place on this node: HORNHOOF_DISK_DIR, else /disk where it is mounted, else none. */
export function sharedDiskDir(env: Record<string, string | undefined> = process.env): string | null {
  const named = env.HORNHOOF_DISK_DIR?.trim();
  if (named) return named;
  return existsSync(SHARED_DISK_DIR) ? SHARED_DISK_DIR : null;
}

/* The computer's own disk as the updater last measured it: unavailable, with how to put it right, where nothing measured
   it or what it wrote cannot be taken. An old measure keeps its figures and admission takes it for outdated. */
export function readHostDisk(dir: string | null, now: Date = new Date()): DiskMeasure {
  const missing = (why: string) => unavailable('host', 'hostMount', why);
  if (!dir || !isDir(dir)) return missing(NOT_SHARED);
  const file = join(dir, HOST_DISK_FILE);
  if (!existsSync(file)) return missing(NOT_MEASURED);
  const text = readCapped(file);
  if (text === null) return missing(NOT_READ);
  let parsed: ReturnType<typeof Said.safeParse>;
  try {
    parsed = Said.safeParse(JSON.parse(text));
  } catch {
    return missing(NOT_READ);
  }
  if (!parsed.success || Date.parse(parsed.data.at) > now.getTime() + MAX_FUTURE_MS) return missing(NOT_READ);
  const said = parsed.data;
  if ('why' in said) return missing(said.why);
  return measured('host', 'hostMount', { total: said.total, free: said.free }, new Date(said.at));
}

function isDir(path: string): boolean {
  try {
    return statSync(path).isDirectory();
  } catch {
    return false;
  }
}
