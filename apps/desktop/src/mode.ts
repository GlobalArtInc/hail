import type { BackendKind } from './backend/types';

export function selectBackend(value: string | undefined): BackendKind {
  return value === 'mock' ? 'mock' : 'tauri';
}

export const BACKEND_KIND: BackendKind = selectBackend(import.meta.env.VITE_BACKEND);

export const MOCK_AVAILABLE = BACKEND_KIND === 'mock';
