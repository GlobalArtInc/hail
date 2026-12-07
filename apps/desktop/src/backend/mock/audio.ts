import { DEFAULT_AUDIO_DEVICE } from '../types';
import type { AudioState } from '../types';

export type AudioSlot = 'input' | 'output' | 'ringer';

function active(audio: AudioState, slot: AudioSlot, choice: string): string {
  if (choice !== DEFAULT_AUDIO_DEVICE) {
    return choice;
  }
  const devices = slot === 'input' ? audio.inputs : audio.outputs;
  return devices[0]?.id ?? '';
}

export function selectAudio(audio: AudioState, slot: AudioSlot, choice: string): AudioState {
  const id = active(audio, slot, choice);
  switch (slot) {
    case 'input':
      return { ...audio, inputChoice: choice, inputId: id };
    case 'output':
      return { ...audio, outputChoice: choice, outputId: id };
    case 'ringer':
      return { ...audio, ringerChoice: choice, ringerId: id };
  }
}
