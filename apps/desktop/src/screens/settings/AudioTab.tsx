import { useActions, useSnapshot } from '../../backend/react';
import type { AudioDevice } from '../../backend/types';
import { Banner, Button, Checkbox, LevelMeter, Select } from '../../design';
import { useT } from '../../i18n/react';
import { SettingsFrame } from './SettingsFrame';

function options(devices: readonly AudioDevice[]) {
  return devices.map((device) => ({ value: device.id, label: device.name }));
}

export function AudioTab() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const { audio } = snapshot;
  const denied = audio.permission === 'denied';
  return (
    <SettingsFrame route="settings-audio">
      <div className="prefs-detail prefs-wide">
        {denied ? (
          <Banner
            tone="danger"
            icon="mic-off"
            role="alert"
            title={t('app.audio.denied.title')}
            actions={<Button size="sm">{t('app.audio.denied.open')}</Button>}
          >
            {t('app.audio.denied.body')}
          </Banner>
        ) : null}
        <div className="stack">
          <div className="audio-row">
            <label className="label" htmlFor="audio-mic">
              {t('app.audio.microphone')}
            </label>
            <Select
              id="audio-mic"
              value={audio.inputId}
              options={options(audio.inputs)}
              onChange={actions.setAudioInput}
            />
            <LevelMeter label={t('app.audio.level')} percent={denied ? 0 : audio.levelPercent} />
          </div>
          <div className="audio-row">
            <label className="label" htmlFor="audio-speaker">
              {t('app.audio.speaker')}
            </label>
            <Select
              id="audio-speaker"
              value={audio.outputId}
              options={options(audio.outputs)}
              onChange={actions.setAudioOutput}
            />
            <Button
              size="sm"
              icon={audio.test === 'tone' ? 'pause' : 'play'}
              onClick={() => {
                actions.playTest(audio.test === 'tone' ? 'idle' : 'tone');
              }}
            >
              {audio.test === 'tone' ? t('app.audio.stop') : t('app.audio.test_tone')}
            </Button>
          </div>
          <div className="audio-row">
            <label className="label" htmlFor="audio-ringer">
              {t('app.audio.ringer')}
            </label>
            <Select
              id="audio-ringer"
              value={audio.ringerId}
              options={options(audio.outputs)}
              onChange={actions.setAudioRinger}
            />
            <Button
              size="sm"
              icon={audio.test === 'ring' ? 'pause' : 'play'}
              onClick={() => {
                actions.playTest(audio.test === 'ring' ? 'idle' : 'ring');
              }}
            >
              {audio.test === 'ring' ? t('app.audio.stop') : t('app.audio.test_ring')}
            </Button>
          </div>
          <div className="audio-row">
            <span />
            <Checkbox checked={audio.noiseReduction} onChange={actions.setNoiseReduction}>
              {t('app.audio.noise')}
            </Checkbox>
            <span />
          </div>
          <div className="audio-row">
            <span />
            <Checkbox checked={audio.autoGain} onChange={actions.setAutoGain}>
              {t('app.audio.agc')}
            </Checkbox>
            <span />
          </div>
          <p className="hint">{t('app.audio.hint')}</p>
        </div>
      </div>
    </SettingsFrame>
  );
}
