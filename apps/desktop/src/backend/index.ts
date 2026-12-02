import { MockBackend } from './mock/MockBackend';
import { TauriBackend } from './tauri/TauriBackend';
import type { BackendKind, HailBackend } from './types';

export function resolveBackendKind(): BackendKind {
  const configured = import.meta.env.VITE_BACKEND;
  if (configured === 'mock' || configured === 'tauri') {
    return configured;
  }
  return import.meta.env.DEV ? 'mock' : 'tauri';
}

export function createBackend(kind: BackendKind, scenario?: string): HailBackend {
  return kind === 'mock' ? new MockBackend(scenario) : new TauriBackend();
}

export function devToolsAvailable(kind: BackendKind): boolean {
  return import.meta.env.DEV && kind === 'mock';
}
