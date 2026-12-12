const { defineConfig } = require('@playwright/test');

module.exports = defineConfig({
  testDir: __dirname,
  testMatch: 'picker.spec.cjs',
  outputDir: __dirname + '/../../.metrics/launch-browser',
  workers: 2,
  timeout: 90_000,
  projects: ['chromium', 'firefox', 'webkit'].flatMap(browserName =>
    [390, 1280].map(width => ({
      name: browserName + '-' + width,
      use: {browserName, viewport: {width, height: 860}, screenshot: 'only-on-failure'},
    }))),
});
