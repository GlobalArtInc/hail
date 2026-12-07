import type { ReactNode } from 'react';
import type { AudioDevice } from '../../backend/types';
import { DEFAULT_AUDIO_DEVICE } from '../../backend/types';
import { Select } from '../../design';
import { useT } from '../../i18n/react';
import { isListed, selectable } from './audioChoices';

interface AudioDeviceRowProps {
  readonly id: string;
  readonly label: string;
  readonly devices: readonly AudioDevice[];
  readonly choice: string;
  readonly disabled: boolean;
  readonly onSelect: (deviceId: string) => void;
  readonly trailing?: ReactNode;
}

export function AudioDeviceRow({
  id,
  label,
  devices,
  choice,
  disabled,
  onSelect,
  trailing,
}: AudioDeviceRowProps) {
  const t = useT();
  const options = [
    { value: DEFAULT_AUDIO_DEVICE, label: t('app.audio.default') },
    ...selectable(devices).map((device) => ({ value: device.id, label: device.name })),
    ...(isListed(devices, choice)
      ? []
      : [{ value: choice, label: t('app.audio.unavailable_device') }]),
  ];
  return (
    <div className="audio-row">
      <label className="label" htmlFor={id}>
        {label}
      </label>
      <Select
        id={id}
        value={choice}
        options={options}
        disabled={disabled}
        onChange={(value) => {
          if (isListed(devices, value)) {
            onSelect(value);
          }
        }}
      />
      {trailing ?? <span />}
    </div>
  );
}
