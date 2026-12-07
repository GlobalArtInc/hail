import { useBackend } from '../../backend/react';

export function useUnreleasedControls(): boolean {
  return useBackend().kind === 'mock';
}
