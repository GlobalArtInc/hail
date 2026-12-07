import { useEffect } from 'react';
import { useSnapshot } from '../backend/react';
import { useSoundPreferences, useToneOutput } from './react';
import { incomingSound } from './ringtone';
import { ringtoneRequest, waitingToneRequest } from './tones';

export function useIncomingSounds(): void {
  const output = useToneOutput();
  const preferences = useSoundPreferences();
  const { incoming, calls, settings } = useSnapshot();
  const sound =
    preferences.ringtone && !settings.doNotDisturb ? incomingSound(incoming, calls) : null;

  useEffect(() => {
    if (sound === null) {
      return undefined;
    }
    const handle = output.start(sound === 'ringtone' ? ringtoneRequest() : waitingToneRequest());
    return () => {
      handle.stop();
    };
  }, [sound, output]);
}
