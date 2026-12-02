import { loadMockBackend } from '../dev/entry';
import { MOCK_AVAILABLE } from '../mode';
import { TauriBackend } from './tauri/TauriBackend';
import type { BackendKind, HailBackend } from './types';

export function resolveBackendKind(): BackendKind {
  if (!MOCK_AVAILABLE) {
    return 'tauri';
  }
  return import.meta.env.VITE_BACKEND === 'tauri' ? 'tauri' : 'mock';
}

export async function createBackend(kind: BackendKind, scenario?: string): Promise<HailBackend> {
  if (kind === 'tauri') {
    return new TauriBackend();
  }
  if (loadMockBackend === null) {
    throw new Error('The mock backend is not part of this build');
  }
  return loadMockBackend(scenario);
}

export function devToolsAvailable(kind: BackendKind): boolean {
  return MOCK_AVAILABLE && kind === 'mock';
}
