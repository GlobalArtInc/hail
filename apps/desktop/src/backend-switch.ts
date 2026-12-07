import type { BackendKind } from './backend/types';

export type BuildEnvironment = Readonly<Record<string, string | undefined>>;

export function selectBackend(value: string | undefined): BackendKind {
  return value === 'mock' ? 'mock' : 'tauri';
}

export function bakedBackend(env: BuildEnvironment): BackendKind {
  if (env.TAURI_ENV_PLATFORM !== undefined) {
    return 'tauri';
  }
  return selectBackend(env.VITE_BACKEND);
}
