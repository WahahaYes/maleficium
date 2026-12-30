import { defineConfig } from '@playwright/test';

/** The tests of the window, which have a configuration of their own. */
const WINDOW = 'window.spec.ts';
/** Those, and the tests of what does not depend on the browser. */
const ONE_BROWSER = [WINDOW, 'paper.spec.ts'];

export default defineConfig({
  testDir: '.',
  globalSetup: './pages.ts',
  outputDir: '../target/page-tests/results',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  // Each browser takes up to 700 MB.
  workers: 2,
  reporter: 'list',
  expect: { toPass: { timeout: 5_000 } },
  use: { actionTimeout: 5_000, viewport: { width: 1280, height: 720 } },
  projects: [
    { name: 'chromium', use: { browserName: 'chromium' }, testIgnore: WINDOW },
    { name: 'firefox', use: { browserName: 'firefox' }, testIgnore: ONE_BROWSER },
    { name: 'webkit', use: { browserName: 'webkit' }, testIgnore: ONE_BROWSER },
  ],
});
