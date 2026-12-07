import type { Call } from '../backend/types';

export function ringbackWanted(calls: readonly Call[]): boolean {
  if (calls.some((call) => call.phase === 'talking')) {
    return false;
  }
  const setup = calls.filter(
    (call) => call.direction === 'outgoing' && !call.ending && call.signalling !== null,
  );
  return (
    setup.some((call) => call.signalling === 'ringing') &&
    !setup.some((call) => call.signalling === 'early-media')
  );
}
