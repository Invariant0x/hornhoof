import { basename, dirname, join, matchesGlob, relative, resolve, sep } from 'node:path';
import { Command, RepositoryPath } from '@hornhoof/protocol';
import { z } from 'zod';
import type { RepositoryFiles } from './agent-fs.js';

/* The test services a repository declares for the checks run in it (#2091): each kept warm, one set per machine, and a
   piece of each given to one run, made and dropped by the commands declared here. Hornhoof knows no service: a SQL or other
   database, a queue or a cache is what its commands make it. In a file of its own, as test-environment.json is strict and a
   node before this one would refuse a key it does not know. */
export const WARM_SERVICES = '.hornhoof/warm-services.json';

const EnvName = z.string().regex(/^[A-Z][A-Z0-9_]{0,63}$/);
const Globs = z.array(RepositoryPath).max(1000);
export const WarmService = z.strictObject({
  id: z.string().regex(/^[a-z][a-z0-9-]{0,31}$/),
  /* Runs while the service is up: the node starts it once for the machine, and again when it ends. {state} is the folder
     the machine keeps for the service. None for one that is only what its build made, as files a run reads. */
  start: Command.optional(),
  /* Ends with 0 once the service answers; with start, and only with it. */
  ready: Command.optional(),
  /* What every piece is made from, as a migrated template database: made once for each digest of its inputs, {digest}. */
  build: z.strictObject({ inputs: Globs.min(1), command: Command }).optional(),
  /* One run's own piece, {piece}, made from the build of the run's own inputs. create prints the variables the run gets, one
     NAME=value a line, of those env names; list prints the pieces there are, one a line. */
  piece: z.strictObject({ create: Command, drop: Command, list: Command, env: z.array(EnvName).min(1).max(16) }),
  /* The runs that need it: of one of these programs, that take a test file of these, or name none in a folder that has them. */
  uses: z.strictObject({ programs: z.array(z.string().regex(/^[A-Za-z0-9._-]{1,64}$/)).min(1).max(64), files: Globs.min(1), without: Globs.optional() }),
});
export type WarmService = z.infer<typeof WarmService>;
export const WarmServices = z.strictObject({ version: z.literal(1), services: z.array(WarmService).max(16) })
  .refine(value => new Set(value.services.map(service => service.id)).size === value.services.length, 'Service identifiers must be distinct.')
  .refine(value => value.services.every(service => !service.start === !service.ready), 'A service that starts says when it is ready, and only one that starts.');
export type WarmServices = z.infer<typeof WarmServices>;

/* The repository a check runs in, as the folder above its own that declares the services, or none. */
export async function declaringRepository(files: RepositoryFiles, cwd: string, signal?: AbortSignal): Promise<string | null> {
  for (let dir = resolve(cwd); ; dir = dirname(dir)) {
    if (await files.entry(join(dir, WARM_SERVICES), signal)) return dir;
    if (await files.entry(join(dir, '.git'), signal) || dirname(dir) === dir) return null;
  }
}

/* The most a declaration is read of, and the most files and folders one walk of a repository lists. */
const DECLARATION_BYTES = 256 * 1024;
export const WALK_ENTRIES = 200_000;

export async function readWarmServices(files: RepositoryFiles, repository: string, signal?: AbortSignal): Promise<WarmServices> {
  const text = await files.readWithin(join(repository, WARM_SERVICES), repository, DECLARATION_BYTES, signal);
  if (text === null) throw new Error(`${WARM_SERVICES} is gone.`);
  const parsed = WarmServices.safeParse(JSON.parse(text));
  if (!parsed.success) throw new Error(`${WARM_SERVICES} is not valid: ${parsed.error.issues[0]?.message ?? 'unknown problem'}.`);
  return parsed.data;
}

/* The name a program goes by in a command: its file's, without a script's extension. */
const programName = (word: string) => basename(word).replace(/\.(?:c|m)?js$/, '');
const INTERPRETERS = new Set(['node', 'npx', 'npm', 'pnpm', 'yarn', 'bun', 'exec']);

/* The program a check runs, past node, npx and the like that start it; the words after it are its own. */
function program(command: readonly string[]): { name: string; rest: readonly string[] } | null {
  for (let i = 0; i < command.length; i++) {
    const word = command[i]!;
    if (word.startsWith('-')) continue;
    const name = programName(word);
    if (!INTERPRETERS.has(name)) return { name, rest: command.slice(i + 1) };
  }
  return null;
}

const toPosix = (path: string) => path.split(sep).join('/');
const matches = (path: string, globs: readonly string[] | undefined) => (globs ?? []).some(glob => matchesGlob(path, glob));
/* Where a glob's files are: the folders before its first pattern. */
export const globBase = (glob: string) => glob.split('/').filter((_part, i, parts) => !parts.slice(0, i + 1).some(part => /[*?[{]/.test(part))).join('/');

/* A test program's options that name the folder its files are in, and those whose next word is their own value, as a test's
   name, a config, a project or a count, in either spelling: never a file the run takes. */
const ROOTS = new Set(['--root', '-r', '--dir']);
const VALUED = new Set(['-t', '--testNamePattern', '--test-name-pattern', '-g', '--grep', '-k', '-c', '--config', '-p', '--project', '--reporter', '--reporters',
  '--outputFile', '--output-file', '--output', '--exclude', '--environment', '--mode', '--pool', '--shard', '-j', '--workers', '--maxWorkers', '--max-workers',
  '--maxConcurrency', '--max-concurrency', '--bail', '--retry', '--retries', '--timeout', '--testTimeout', '--test-timeout', '--hookTimeout', '--hook-timeout',
  '--teardownTimeout', '--teardown-timeout', '-m', '--maxfail', '--tb']);
/* Options known to take no value, so the word after one is the run's own. */
const FLAGS = new Set(['--run', '--watch', '-w', '--silent', '--coverage', '--update', '-u', '--passWithNoTests', '--allowOnly', '--globals', '--isolate', '--ui',
  '--typecheck', '--logHeapUsage', '--hideSkippedTests', '--clearScreen', '--standalone', '--fileParallelism', '--printConsoleTrace', '--includeTaskLocation',
  '--expandSnapshotDiff', '-x', '-q', '-s', '-v', '-vv', '--lf', '--ff']);
const SUBCOMMANDS = new Set(['run', 'watch', 'dev', 'test', 'related', 'list', 'bench']);

/* The folder an option of a run names, '' for the run's own, and the words that pick test files in it, each without the line
   it picks. A related run's words are sources, whose tests only the program knows. A word after an option not known here
   may be that option's value as well as a file, as 0 of --sequence.seed 0 is: it picks no file, and leaves the run loose, one
   that may take any test file of its folder (#2229). */
function picks(words: readonly string[]): { root: string; named: string[]; loose: boolean } {
  const named: string[] = [];
  let root = '', loose = false, unknown = false;
  for (let i = 0; i < words.length; i++) {
    const word = words[i]!;
    if (!word.startsWith('-')) {
      if (unknown) loose = true; else named.push(word);
      unknown = false;
      continue;
    }
    const [option, joined] = word.split('=', 2) as [string, string?];
    unknown = false;
    if (ROOTS.has(option)) root = joined ?? words[++i] ?? '';
    else if (joined === undefined && VALUED.has(option)) i++;
    else unknown = mayTakeValue(option, joined);
  }
  return { root, named: testWords(named), loose };
}

/* Whether an option not known here may take the next word as its value: one written apart from any value, and neither the end
   of options, a known flag nor a negated one. */
const mayTakeValue = (option: string, joined: string | undefined): boolean =>
  joined === undefined && option !== '--' && !FLAGS.has(option) && !option.startsWith('--no-');

/* Of a run's words that are no options, those that pick test files: past its subcommand, each without its line. */
function testWords(words: readonly string[]): string[] {
  const related = words[0] === 'related';
  const rest = SUBCOMMANDS.has(words[0] ?? '') ? words.slice(1) : words;
  return related ? [] : rest.map(word => word.replace(/(?::\d+)+$/, ''));
}

/* The repository's files the words pick, as Vitest reads a word: the file or folder it names, else each file below the run's
   folder whose path from there has it. A word that is neither, as the value of an option not known here, picks none.
   unseen: a word names something none of whose files the node lists, as what is behind a link or outside the repository. */
async function pickedFiles(files: RepositoryFiles, repository: string, folder: string, named: readonly string[], signal?: AbortSignal): Promise<{ picked: string[]; unseen: boolean }> {
  const below = (path: string) => files.files(path, repository, WALK_ENTRIES, signal);
  const picked: string[] = [];
  let all: string[] | undefined, unseen = false;
  for (const word of named) {
    const path = resolve(folder, word), part = word.toLowerCase();
    if (await files.entry(path, signal)) {
      const found = await below(path);
      unseen ||= !found.length;
      picked.push(...found);
    } else {
      all ??= await below(folder);
      picked.push(...all.filter(file => toPosix(relative(folder, file)).toLowerCase().includes(part)));
    }
  }
  return { picked: picked.map(file => toPosix(relative(repository, file))), unseen };
}

/* Whether a run needs the service: it takes one of the service's test files; or, with no file picked or loose, its folder,
   here, has some. A run that may take more than its words pick is never left without a service those files need. */
function usesService(service: WarmService, here: string, files: readonly string[], loose: boolean): boolean {
  const there = () => service.uses.files.some(glob => { const base = globBase(glob); return here === '' || base === here || base.startsWith(`${here}/`) || here.startsWith(`${base}/`); });
  if (!files.length) return there();
  return files.some(file => matches(file, service.uses.files) && !matches(file, service.uses.without)) || (loose && there());
}

/* The services of the declaration a check needs: none for a program none of them names. */
export async function servicesNeeded(files: RepositoryFiles, declaration: WarmServices, repository: string, cwd: string, command: readonly string[], signal?: AbortSignal): Promise<WarmService[]> {
  const run = program(command);
  if (!run) return [];
  const asked = declaration.services.filter(service => service.uses.programs.includes(run.name));
  if (!asked.length) return [];
  const { root, named, loose } = picks(run.rest), folder = resolve(cwd, root);
  const { picked, unseen } = await pickedFiles(files, repository, folder, named, signal), here = toPosix(relative(repository, folder));
  return asked.filter(service => usesService(service, here, picked, loose || unseen));
}
