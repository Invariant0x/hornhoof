import { basename } from 'node:path';
import { LIGHT_CHECK_TOOLS } from './command-guard.js';

/* Which commands under a machine check slot are light: checks of types, lint, format and quality, and of the test files a
   runner is given, which need little disk beside the files they read. A build, a browser suite, an image or an install is
   heavy and keeps the larger level of free space the node waits for, and so is a test runner given no test file, which
   runs a whole suite, or a folder, or only files it leaves out, or asked for coverage, and crapper that runs the tests with
   coverage. A command that is not known to be light is heavy. */

const TESTS = new Set(['vitest', 'jest', 'pytest']);
const LIGHT = new Set([...LIGHT_CHECK_TOOLS, ...TESTS]);
/* A test file as a runner is given it: a.test.ts, b.spec.jsx, test_c.py or d_test.py, also with the case after ::, whatever
   that holds. The case runs to the end of the word, line breaks too, so a word is read once however an agent makes it. */
const TEST_FILE = /(?:\.(?:test|spec)\.[cm]?[jt]sx?|(?:^|\/)test_[^/]*\.py|_test\.py)(?:::.*)?$/s;
/* A folder as a runner is given it, which runs every test file in it: src/, tests/, . or .. */
const FOLDER = /(?:^|\/)\.{0,2}$/;
/* An option's name, and the words in the names of the options that tell a runner what to leave out: --exclude, --ignore,
   --ignore-glob, --deselect, --testPathIgnorePatterns. Two checks, each read once, as an agent may make the word long. */
const OPTION_NAME = /^--?[a-z-]+$/i;
const LEAVING = /ignore|exclude|deselect/i;
/* Coverage, as vitest, jest and pytest are asked for it: it writes data of every file a test reaches. */
const COVERAGE = /^--(?:coverage|cov|collect-?coverage)(?:$|[.=-])/i;
/* crapper runs the tests with coverage itself unless it reads what a test run already wrote or a saved report. */
const CRAPPER_READS = /^--(?:use-existing-coverage|coverage-report)(?:$|=)/;
const PYTHON = new Set(['python', 'python3']);
/* Programs that run the next word as a program, after their own options. */
const RUNNERS = new Set(['npx', 'bunx', 'pnpx', 'yarn']);
/* Package managers that do so after one of these words: pnpm exec tsc, npm exec -- eslint. */
const EXEC = new Set(['npm', 'pnpm']);
const NODE = new Set(['node', 'nodejs']);
const HOPS = 8;

const program = (word: string) => basename(word).replace(/\.[cm]?js$/, '');
const options = (words: readonly string[]) => {
  let at = 0;
  while (words[at]?.startsWith('-')) at++;
  return at;
};
/* Vitest in a browser needs the browser and its files. */
const browser = (words: readonly string[]) => words.some(word => word === '--browser' || word.startsWith('--browser.') || word.startsWith('--browser='));
const leavesOut = (word: string) => OPTION_NAME.test(word) && LEAVING.test(word);
const isTestFile = (word: string) => TEST_FILE.test(word);
const isFolder = (word: string) => FOLDER.test(word);
const isCoverage = (word: string) => COVERAGE.test(word);
/* The words that name what a runner runs: not its options, nor what an option that leaves files out names, after its = or as
   the words that follow it up to the next option. */
function given(words: readonly string[]): string[] {
  const named: string[] = [];
  let leaving = false;
  for (const word of words) {
    if (word.startsWith('-')) leaving = leavesOut(word);
    else if (!leaving) named.push(word);
  }
  return named;
}
/* A test runner is light given test files by name and no folder, without a browser or coverage; crapper when it runs no test;
   another tool of types, style or quality always. */
function testsNamed(words: readonly string[]): boolean {
  const named = given(words);
  return named.some(isTestFile) && !named.some(isFolder) && !browser(words) && !words.some(isCoverage);
}
const light = (name: string, words: readonly string[]) => {
  if (name === 'crapper') return words.some(word => CRAPPER_READS.test(word));
  return !TESTS.has(name) || testsNamed(words);
};

/* A program and the words after it. */
type Step = { name: string; rest: readonly string[] };

/* Where, in the words after a program, the program it runs begins; null for a program that runs none. */
function runsFrom({ name, rest }: Step): number | null {
  if (PYTHON.has(name)) return rest[0] === '-m' ? 1 : null;
  if (NODE.has(name) || RUNNERS.has(name)) return options(rest);
  return EXEC.has(name) && rest[0] === 'exec' ? 1 + options(rest.slice(1)) : null;
}

/* The program a wrapper runs, with the words after it. */
function inner(step: Step): Step | null {
  const from = runsFrom(step), word = from === null ? undefined : step.rest[from];
  return word === undefined ? null : { name: program(word), rest: step.rest.slice(from! + 1) };
}

export function lightCheck(command: readonly string[]): boolean {
  let step: Step | null = { name: program(command[0] ?? ''), rest: command.slice(1) };
  for (let hop = 0; step && hop < HOPS; hop++) {
    if (LIGHT.has(step.name)) return light(step.name, step.rest);
    step = inner(step);
  }
  return false;
}
