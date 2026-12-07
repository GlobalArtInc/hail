import { afterEach, describe, expect, it, vi } from 'vitest';
import { selectBackend } from './mode';

describe('backend switch', () => {
  it('turns the mock backend on only for the exact build value', () => {
    expect(selectBackend('mock')).toBe('mock');
    for (const value of [undefined, '', 'tauri', 'MOCK', ' mock', 'mock ', 'true', '1']) {
      expect(selectBackend(value)).toBe('tauri');
    }
  });
});

describe('app backend', () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
  });

  it('uses the real backend and hides dev tools unless the build names the mock', async () => {
    for (const value of [undefined, 'tauri', '']) {
      vi.stubEnv('VITE_BACKEND', value);
      vi.resetModules();
      const backend = await import('./backend');
      const mode = await import('./mode');
      expect(import.meta.env.DEV).toBe(true);
      expect(backend.resolveBackendKind()).toBe('tauri');
      expect(backend.devToolsAvailable('mock')).toBe(false);
      expect(mode.MOCK_AVAILABLE).toBe(false);
    }
    vi.stubEnv('VITE_BACKEND', 'mock');
    vi.resetModules();
    const backend = await import('./backend');
    expect(backend.resolveBackendKind()).toBe('mock');
    expect(backend.devToolsAvailable('mock')).toBe(true);
  });
});
