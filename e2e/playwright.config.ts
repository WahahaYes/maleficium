import { defineConfig } from '@playwright/test';

/** The tests of what does not depend on the browser. */
const ONE_BROWSER = 'paper.spec.ts';

export default defineConfig({
  testDir: '.',
  testMatch: ['page.spec.ts', ONE_BROWSER],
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
    { name: 'chromium', use: { browserName: 'chromium' } },
    { name: 'firefox', use: { browserName: 'firefox' }, testIgnore: ONE_BROWSER },
    { name: 'webkit', use: { browserName: 'webkit' }, testIgnore: ONE_BROWSER },
  ],
});
