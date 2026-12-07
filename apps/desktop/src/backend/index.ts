import { loadMockBackend } from '../dev/entry';
import { BACKEND_KIND, MOCK_AVAILABLE } from '../mode';
import { TauriBackend } from './tauri/TauriBackend';
import type { BackendKind, HailBackend } from './types';

export function resolveBackendKind(): BackendKind {
  return BACKEND_KIND;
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
