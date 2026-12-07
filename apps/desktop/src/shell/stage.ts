import { useBackend } from '../backend/react';

export function useStagedSections(): boolean {
  return useBackend().kind === 'mock';
}
