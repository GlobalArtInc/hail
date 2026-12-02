import { fileURLToPath } from 'node:url';
import react from '@vitejs/plugin-react';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import manifest from './package.json' with { type: 'json' };

type Backend = 'mock' | 'tauri';

function bakedBackend(command: 'build' | 'serve'): Backend | undefined {
  if (process.env.TAURI_ENV_PLATFORM !== undefined) {
    return 'tauri';
  }
  if (command === 'build') {
    return process.env.VITE_BACKEND === 'mock' ? 'mock' : 'tauri';
  }
  return undefined;
}

const DEV_ENTRY = fileURLToPath(new URL('./src/dev/entry.ts', import.meta.url));
const DEV_ENTRY_STUB = [
  'export const loadMockBackend = null;',
  'export const DevPanel = null;',
  'export const MenuBarPreview = null;',
].join('\n');

function withoutDevTools(): Plugin {
  return {
    name: 'hail-without-dev-tools',
    enforce: 'pre',
    load(id) {
      return id === DEV_ENTRY ? DEV_ENTRY_STUB : null;
    },
  };
}

export default defineConfig(({ command }) => {
  const backend = bakedBackend(command);
  return {
    base: './',
    plugins: [react(), ...(command === 'build' && backend !== 'mock' ? [withoutDevTools()] : [])],
    clearScreen: false,
    define: {
      'import.meta.env.VITE_APP_VERSION': JSON.stringify(manifest.version),
      ...(backend === undefined ? {} : { 'import.meta.env.VITE_BACKEND': JSON.stringify(backend) }),
    },
    server: { port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**'] } },
    build: { target: 'safari17', outDir: 'dist', emptyOutDir: true },
    test: {
      environment: 'jsdom',
      setupFiles: ['./src/test/setup.ts'],
      include: ['src/**/*.test.{ts,tsx}'],
      css: false,
    },
  };
});
