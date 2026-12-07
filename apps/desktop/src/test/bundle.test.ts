import { execFile } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { describe, expect, it } from 'vitest';

const run = promisify(execFile);
const ROOT = join(import.meta.dirname, '../..');
const VITE = join(ROOT, 'node_modules/vite/bin/vite.js');
const MOCK_MARKERS = ['Ana Ribeiro', 'call-marcus', 'devtools.scenario', 'Development controls'];
const BUILD_TIMEOUT_MS = 180_000;

function listFiles(directory: string): readonly string[] {
  return readdirSync(directory, { recursive: true, encoding: 'utf8' }).map((name) =>
    join(directory, name),
  );
}

function buildEnvironment(backend: string | null): NodeJS.ProcessEnv {
  const inherited = Object.entries(process.env).filter(
    ([key]) => !key.startsWith('VITEST') && !key.startsWith('TAURI_ENV') && key !== 'VITE_BACKEND',
  );
  const environment: NodeJS.ProcessEnv = {
    ...Object.fromEntries(inherited),
    NODE_ENV: 'production',
  };
  return backend === null ? environment : { ...environment, VITE_BACKEND: backend };
}

async function buildBundle(backend: string | null): Promise<string> {
  const outDir = mkdtempSync(join(tmpdir(), 'hail-bundle-'));
  try {
    await run(process.execPath, [VITE, 'build', '--outDir', outDir, '--emptyOutDir'], {
      cwd: ROOT,
      env: buildEnvironment(backend),
    });
    return listFiles(outDir)
      .filter((path) => /\.(js|css|html)$/.test(path))
      .map((path) => `${path}\n${readFileSync(path, 'utf8')}`)
      .join('\n');
  } finally {
    rmSync(outDir, { recursive: true, force: true });
  }
}

describe('production bundle', () => {
  it(
    'ships the mock backend, fixtures and dev tools only in a mock build',
    async () => {
      const shipped = await buildBundle('tauri');
      const unset = await buildBundle(null);
      const mock = await buildBundle('mock');
      for (const marker of MOCK_MARKERS) {
        expect(mock).toContain(marker);
        expect(shipped).not.toContain(marker);
        expect(unset).not.toContain(marker);
      }
      expect(shipped).not.toMatch(/MockBackend|DevPanel|MenuBarPreview/);
      expect(unset).not.toMatch(/MockBackend|DevPanel|MenuBarPreview/);
    },
    BUILD_TIMEOUT_MS,
  );
});
