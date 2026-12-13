/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import process from 'node:process';
import { readFileSync } from 'node:fs';
const host = process.env.TAURI_DEV_HOST;
// scripts/dev.sh picks a free pair and exports DEV_PORT. Unset means
// tauri.conf.json's devUrl, 1420.
const port = Number(process.env.DEV_PORT ?? 1420);
// The app version shown in the UI, from the manifest release.sh bumps.
const version = (JSON.parse(readFileSync('package.json', 'utf8')) as { version: string }).version;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],
  define: { __APP_VERSION__: JSON.stringify(version) },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. the devUrl names this exact port, fail if it is not available
  server: {
    port,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: port + 1,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri` and the cargo `target`
      ignored: ['**/src-tauri/**', '**/target/**'],
    },
  },
  // Unit tests: pure logic and injected-IO hooks under src/. Node, not a DOM:
  // nothing here renders.
  test: {
    environment: 'node',
    include: ['src/**/*.test.{ts,tsx}', 'embed-runtime/**/*.test.ts'],
    pool: 'forks',
    testTimeout: 5_000,
    coverage: {
      provider: 'v8',
      reporter: ['text', 'lcov'],
    },
  },
}));
