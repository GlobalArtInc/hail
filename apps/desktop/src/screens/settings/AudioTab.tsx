import { useActions, useSnapshot } from '../../backend/react';
import { Banner, Button, Checkbox, EmptyState, LevelMeter, Spinner } from '../../design';
import { useT } from '../../i18n/react';
import { AudioDeviceRow } from './AudioDeviceRow';
import { SettingsFrame } from './SettingsFrame';
import { SoundsSection } from './SoundsSection';
import { useUnreleasedControls } from './capabilities';

function AudioContent() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const unreleased = useUnreleasedControls();
  const { audio } = snapshot;
  const denied = audio.permission === 'denied';
  const unavailable = !audio.available;
  if (snapshot.core.status === 'failed') {
    return (
      <EmptyState
        error
        icon="circle-alert"
        title={t('app.audio.core_failed.title')}
        body={t('app.audio.core_failed.body')}
      />
    );
  }
  if (snapshot.core.status !== 'running') {
    return (
      <p className="row center" role="status">
        <Spinner />
        <span>{t('app.audio.loading')}</span>
      </p>
    );
  }
  return (
    <div className="stack">
      {unavailable ? (
        <Banner
          tone="warning"
          icon="mic-off"
          role="status"
          title={t('app.audio.unavailable.title')}
        >
          {t('app.audio.unavailable.body')}
        </Banner>
      ) : null}
      <AudioDeviceRow
        id="audio-mic"
        label={t('app.audio.microphone')}
        devices={audio.inputs}
        choice={audio.inputChoice}
        disabled={unavailable}
        onSelect={actions.setAudioInput}
        trailing={
          unreleased ? (
            <LevelMeter label={t('app.audio.level')} percent={denied ? 0 : audio.levelPercent} />
          ) : undefined
        }
      />
      <AudioDeviceRow
        id="audio-speaker"
        label={t('app.audio.speaker')}
        devices={audio.outputs}
        choice={audio.outputChoice}
        disabled={unavailable}
        onSelect={actions.setAudioOutput}
        trailing={
          unreleased ? (
            <Button
              size="sm"
              icon={audio.test === 'tone' ? 'pause' : 'play'}
              onClick={() => {
                actions.playTest(audio.test === 'tone' ? 'idle' : 'tone');
              }}
            >
              {audio.test === 'tone' ? t('app.audio.stop') : t('app.audio.test_tone')}
            </Button>
          ) : undefined
        }
      />
      <AudioDeviceRow
        id="audio-ringer"
        label={t('app.audio.ringer')}
        devices={audio.outputs}
        choice={audio.ringerChoice}
        disabled={unavailable}
        onSelect={actions.setAudioRinger}
        trailing={
          unreleased ? (
            <Button
              size="sm"
              icon={audio.test === 'ring' ? 'pause' : 'play'}
              onClick={() => {
                actions.playTest(audio.test === 'ring' ? 'idle' : 'ring');
              }}
            >
              {audio.test === 'ring' ? t('app.audio.stop') : t('app.audio.test_ring')}
            </Button>
          ) : undefined
        }
      />
      {unreleased ? (
        <>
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
        </>
      ) : null}
      <p className="hint">{t('app.audio.hint_apply')}</p>
    </div>
  );
}

export function AudioTab() {
  const t = useT();
  const snapshot = useSnapshot();
  const unreleased = useUnreleasedControls();
  const denied = snapshot.audio.permission === 'denied';
  return (
    <SettingsFrame route="settings-audio">
      <div className="prefs-detail prefs-wide">
        {denied ? (
          <Banner
            tone="danger"
            icon="mic-off"
            role="alert"
            title={t('app.audio.denied.title')}
            actions={
              unreleased ? <Button size="sm">{t('app.audio.denied.open')}</Button> : undefined
            }
          >
            {t('app.audio.denied.body')}
          </Banner>
        ) : null}
        <AudioContent />
        <SoundsSection />
      </div>
    </SettingsFrame>
  );
}
