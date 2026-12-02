import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

const tauriBackend = process.env.TAURI_ENV_PLATFORM !== undefined;

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  define: tauriBackend ? { 'import.meta.env.VITE_BACKEND': JSON.stringify('tauri') } : {},
  server: { port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**'] } },
  build: { target: 'safari17', outDir: 'dist', emptyOutDir: true },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    css: false,
  },
});
