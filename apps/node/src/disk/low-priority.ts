import { execFile } from 'node:child_process';
import { accessSync, constants } from 'node:fs';
import { delimiter, join } from 'node:path';

/* The disk's care reads and writes much of the machine's disk: du of each folder, rm of what goes, dedupe's hashing. On a
   machine where several nodes share one disk, that held turns and checks back (#2393), so it runs last in line for the disk
   and the processor: ionice's idle class and nice 19, each where the machine has it. Without either, a command runs as
   before, and the node says so once. */
const IDLE_DISK = ['-c3'];
const LOWEST_CPU = ['-n', '19'];

export type Command = { program: string; args: string[] };
type Found = { path: string | undefined; ionice: string | null; nice: string | null };

/* Where a program is on a PATH, or null. */
function onPath(name: string, path: string | undefined): string | null {
  for (const dir of (path ?? '').split(delimiter).filter(Boolean)) {
    const file = join(dir, name);
    try {
      accessSync(file, constants.X_OK);
      return file;
    } catch {
      /* Not in this folder. */
    }
  }
  return null;
}

type Options = { path?: () => string | undefined; log?: (line: string) => void };

export class LowPriority {
  private told = false;
  private found: Found | null = null;

  constructor(private options: Options = {}) {}

  /* Where the node's log is, for the one word on tools the machine does not have. */
  logTo(log: (line: string) => void): void {
    this.options = { ...this.options, log };
  }

  /* What runs in place of a program with its arguments: the same, under nice and ionice where the machine has them. */
  command(program: string, args: string[]): Command {
    const { ionice, nice } = this.tools();
    let command: Command = { program, args };
    if (nice) command = { program: nice, args: [...LOWEST_CPU, command.program, ...command.args] };
    if (ionice) command = { program: ionice, args: [...IDLE_DISK, command.program, ...command.args] };
    return command;
  }

  /* ionice and nice where the PATH has them, looked for again when the PATH changes. */
  private tools(): Found {
    const path = (this.options.path ?? (() => process.env.PATH))();
    if (!this.found || this.found.path !== path) this.found = { path, ionice: onPath('ionice', path), nice: onPath('nice', path) };
    this.tellMissing(this.found);
    return this.found;
  }

  /* Says once what of the two the machine does not have. */
  private tellMissing({ ionice, nice }: Found): void {
    if ((ionice && nice) || this.told) return;
    this.told = true;
    const missing = [ionice ? null : 'ionice', nice ? null : 'nice'].filter(Boolean).join(' and ');
    this.options.log?.(`The disk's care runs du, rm and dedupe without ${missing}, which this machine does not have: at the same priority as everything else.`);
  }
}

/* The one the node's disk care runs its commands through. */
export const lowPriority = new LowPriority();

/* How long rm may take one path away. */
const REMOVE_MS = 10 * 60_000;
/* rm's word to stay on one file system, so a mount in the path keeps what it holds: GNU's, and BSD's on a Mac. */
const ONE_DISK = process.platform === 'darwin' ? '-x' : '--one-file-system';

/* Takes a path away whole, last in line for the disk: rm stays on one file system and takes a link itself, never what it
   points to. A path that is not there is no failure. */
export function removeLowly(path: string, as: { uid: number; gid: number } | null = null, priority: LowPriority = lowPriority): Promise<void> {
  const { program, args } = priority.command('rm', ['-rf', ONE_DISK, '--', path]);
  const env = { PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin' };
  return new Promise((resolve, reject) => {
    execFile(program, args, { env, timeout: REMOVE_MS, ...(as ? { uid: as.uid, gid: as.gid } : {}) }, err => (err ? reject(err) : resolve()));
  });
}
