import { describe, expect, it } from 'vitest';
import { bakedBackend, selectBackend } from './backend-switch';

describe('backend switch', () => {
  it('turns the mock backend on only for the exact build value', () => {
    expect(selectBackend('mock')).toBe('mock');
    for (const value of [undefined, '', 'tauri', 'MOCK', ' mock', 'mock ', 'true', '1']) {
      expect(selectBackend(value)).toBe('tauri');
    }
  });

  it('bakes the real backend unless the build asks for the mock', () => {
    expect(bakedBackend({ VITE_BACKEND: 'mock' })).toBe('mock');
    expect(bakedBackend({})).toBe('tauri');
    expect(bakedBackend({ NODE_ENV: 'development' })).toBe('tauri');
    expect(bakedBackend({ VITE_BACKEND: 'tauri' })).toBe('tauri');
    expect(bakedBackend({ VITE_BACKEND: 'mock', TAURI_ENV_PLATFORM: 'darwin' })).toBe('tauri');
  });
});
