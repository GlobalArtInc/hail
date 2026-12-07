import { useEffect } from 'react';
import { useSnapshot } from '../backend/react';
import { useSoundPreferences, useToneOutput } from './react';
import { ringtoneRequest } from './tones';

export function useIncomingSounds(): void {
  const output = useToneOutput();
  const preferences = useSoundPreferences();
  const { incoming, settings } = useSnapshot();
  const playing = preferences.ringtone && !settings.doNotDisturb && incoming.length > 0;

  useEffect(() => {
    if (!playing) {
      return undefined;
    }
    const handle = output.start(ringtoneRequest());
    return () => {
      handle.stop();
    };
  }, [playing, output]);
}
