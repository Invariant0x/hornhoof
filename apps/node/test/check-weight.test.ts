import { describe, expect, it } from 'vitest';
import { lightCheck } from '../src/check-weight.js';

describe('which commands are light checks', () => {
  it.each([
    ['tsc', '-p', 'apps/node/tsconfig.json', '--noEmit'],
    ['eslint', 'apps/node/src/check-client.ts'],
    ['vitest', 'run', 'apps/node/test/check-client.test.ts'],
    ['jest', 'src/a.test.js'],
    ['/work/hornhoof/node_modules/.bin/tsc', '--noEmit'],
    [process.execPath, '/work/hornhoof/node_modules/typescript/bin/tsc', '-p', 'x'],
    [process.execPath, '/work/hornhoof/node_modules/eslint/bin/eslint.js', 'a.ts'],
    [process.execPath, '/work/hornhoof/node_modules/vitest/vitest.mjs', 'run', 'a.test.ts'],
    [process.execPath, '--max-old-space-size=4096', '/work/hornhoof/node_modules/typescript/bin/tsc'],
    ['node', '--', '/work/hornhoof/node_modules/vitest/vitest.mjs', 'run', 'test/a.test.ts'],
    ['npx', 'tsc', '--noEmit'],
    ['npx', '--no-install', 'vitest', 'run', 'apps/node/test/a.test.ts', '-t', 'one case'],
    ['npx', '--', 'tsc'],
    ['bunx', 'eslint', '.'],
    ['pnpm', 'exec', 'tsc'],
    ['npm', 'exec', '--', 'eslint', 'a.ts'],
    ['mypy', 'src'],
    ['ruff', 'check', '.'],
    ['python3', '-m', 'mypy', '.'],
    ['python', '-m', 'ruff', 'check', 'a.py'],
    ['pytest', 'tests/test_a.py'],
    ['pytest', 'tests/test_a.py::test_one', 'b_test.py'],
    ['vitest', 'run', 'src/a.spec.tsx', 'src/b.test.mjs'],
    ['prettier', '--check', 'a.ts'],
    ['black', '.'],
    /* crapper reads coverage a test run already wrote, or a saved report: it runs no test itself then. */
    ['crapper', '--use-existing-coverage', 'a.ts'],
    ['npx', 'crapper', '--root', '.', 'a.ts', '--coverage-report', 'saved.lcov'],
    ['dryer', 'a.ts'],
    ['biome', 'lint', '.'],
  ])('light: %s', (...command) => {
    expect(lightCheck(command)).toBe(true);
  });

  it.each([
    ['playwright', 'test', 'e2e/a.spec.ts'],
    [process.execPath, '/work/hornhoof/node_modules/playwright/cli.js', 'test'],
    ['npx', 'playwright', 'test'],
    ['vitest', 'run', '--browser'],
    ['vitest', 'run', '--browser.enabled'],
    ['vitest', 'run', 'a.test.ts', '--coverage'],
    /* crapper asked for neither runs the tests with coverage itself. */
    ['crapper', 'a.ts'],
    ['npx', 'crapper', '--root', '.', 'apps/node/src/load.ts'],
    ['npx', 'vitest', 'run', 'a.test.ts', '--coverage.enabled'],
    ['vitest', 'run', 'a.test.ts', '--coverage.enabled=true'],
    ['jest', 'src/a.test.js', '--coverage'],
    ['jest', 'src/a.test.js', '--collectCoverage'],
    ['pytest', 'tests/test_a.py', '--cov=src'],
    ['python', '-m', 'pytest', 'tests/test_a.py', '--cov'],
    ['vitest', 'run'],
    ['npx', '--no-install', 'vitest', 'run'],
    ['node', '--', '/work/hornhoof/node_modules/vitest/vitest.mjs'],
    ['vitest', 'run', 'apps/server/test/'],
    ['vitest', 'run', 'disk-care'],
    ['jest'],
    ['pytest', 'tests'],
    ['npm', 'ci'],
    ['npm', 'install'],
    ['npm', 'run', 'build'],
    ['npm', 'test'],
    ['npx', 'vite', 'build'],
    ['docker', 'build', '.'],
    ['cargo', 'build'],
    ['make'],
    ['node', 'scripts/check-release.mjs'],
    ['node', '-e', 'process.exit(0)'],
    ['bash', '-c', 'tsc'],
    ['npx', '-p', 'typescript', 'tsc'],
    ['tsc-watch'],
    ['webpack', '--mode', 'production'],
    ['stryker', 'run'],
    ['mutator', 'a.ts'],
    ['kcov', 'out', 'a'],
    ['python', '-m', 'build'],
    ['python', 'setup.py'],
    ['xtsc'],
    [],
  ])('heavy: %s', (...command) => {
    expect(lightCheck(command)).toBe(false);
  });

  /* The node judges a command as it takes it, before anything else of it goes on: an agent's words, however they are made,
     cost it no more than reading them once. */
  it('judges words made to make a test file name slow, as long as an agent may send, in a moment', () => {
    const words = ['_test.py::', '.test.ts::', '/test_a.py::'].map(piece => piece.repeat(Math.floor(100_000 / piece.length) - 1) + '\n');
    const command = ['vitest', ...Array.from({ length: 8 }, (_, i) => words[i % words.length]!)];
    const started = performance.now();
    lightCheck(command);
    expect(performance.now() - started).toBeLessThan(1_000);
  });
});
