import { useEffect } from 'react';
import { useSnapshot } from '../backend/react';
import { ringbackWanted } from './ringback';
import { useAudioUnlock, useSoundPreferences, useToneOutput } from './react';
import { ringbackRequest } from './tones';

export function useCallSounds(): void {
  const output = useToneOutput();
  const preferences = useSoundPreferences();
  const { calls } = useSnapshot();
  const playing = preferences.ringback && ringbackWanted(calls);
  const { region } = preferences;
  useAudioUnlock();

  useEffect(() => {
    if (!playing) {
      return undefined;
    }
    const handle = output.start(ringbackRequest(region));
    return () => {
      handle.stop();
    };
  }, [playing, region, output]);
}
