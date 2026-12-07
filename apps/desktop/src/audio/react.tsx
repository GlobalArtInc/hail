import { createContext, useCallback, useContext, useEffect, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';
import { getSoundPreferences, subscribeSoundPreferences } from './preferences';
import { KeyTonePlayer } from './tones';
import type { SoundPreferences, ToneOutput } from './types';
import { webAudioOutput } from './webAudio';

interface ToneOutputProviderProps {
  readonly output: ToneOutput;
  readonly children: ReactNode;
}

const ToneOutputContext = createContext<ToneOutput>(webAudioOutput);
const players = new WeakMap<ToneOutput, KeyTonePlayer>();

function playerFor(output: ToneOutput): KeyTonePlayer {
  const known = players.get(output);
  if (known !== undefined) {
    return known;
  }
  const created = new KeyTonePlayer(output);
  players.set(output, created);
  return created;
}

export function ToneOutputProvider({ output, children }: ToneOutputProviderProps) {
  return <ToneOutputContext.Provider value={output}>{children}</ToneOutputContext.Provider>;
}

export function useToneOutput(): ToneOutput {
  return useContext(ToneOutputContext);
}

export function useSoundPreferences(): SoundPreferences {
  return useSyncExternalStore(subscribeSoundPreferences, getSoundPreferences);
}

export function useKeyTone(): (symbol: string) => void {
  const output = useToneOutput();
  return useCallback(
    (symbol) => {
      if (getSoundPreferences().keyTones) {
        playerFor(output).play(symbol);
      }
    },
    [output],
  );
}

export function useAudioUnlock(): void {
  const output = useToneOutput();
  useEffect(() => {
    const unlock = () => {
      output.prepare();
    };
    window.addEventListener('pointerdown', unlock, { capture: true });
    window.addEventListener('keydown', unlock, { capture: true });
    return () => {
      window.removeEventListener('pointerdown', unlock, { capture: true });
      window.removeEventListener('keydown', unlock, { capture: true });
    };
  }, [output]);
}
