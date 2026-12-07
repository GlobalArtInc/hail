import { DEFAULT_AUDIO_DEVICE } from '../../backend/types';
import type { AudioDevice } from '../../backend/types';

export function selectable(devices: readonly AudioDevice[]): readonly AudioDevice[] {
  return devices.filter((device) => device.id !== '' && device.id !== DEFAULT_AUDIO_DEVICE);
}

export function isListed(devices: readonly AudioDevice[], value: string): boolean {
  return (
    value === DEFAULT_AUDIO_DEVICE || selectable(devices).some((device) => device.id === value)
  );
}
