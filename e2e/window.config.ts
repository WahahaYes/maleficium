import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  testMatch: 'window.spec.ts',
  outputDir: '../target/window-tests/results',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  // Each app takes up to 700 MB.
  workers: 2,
  reporter: 'list',
  timeout: 60_000,
  expect: { timeout: 15_000, toPass: { timeout: 15_000, intervals: [50] } },
});
