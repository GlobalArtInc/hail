import { RINGBACK_REGIONS, setSoundPreferences } from '../../audio/preferences';
import { useSoundPreferences } from '../../audio/react';
import type { RingbackRegion, SoundPreferences } from '../../audio/types';
import { Select, Switch } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';

const REGION_KEYS: Readonly<Record<RingbackRegion, TranslationKey>> = {
  europe: 'app.audio.sounds.region.europe',
  us: 'app.audio.sounds.region.us',
};

export function SoundsSection() {
  const t = useT();
  const preferences = useSoundPreferences();
  const change = (patch: Partial<SoundPreferences>) => {
    setSoundPreferences({ ...preferences, ...patch });
  };
  return (
    <section className="stack" aria-labelledby="sounds-title">
      <h2 id="sounds-title" className="section-title">
        {t('app.audio.sounds.title')}
      </h2>
      <div className="audio-row">
        <span className="label">{t('app.audio.sounds.key_tones')}</span>
        <span>
          <Switch
            label={t('app.audio.sounds.key_tones')}
            checked={preferences.keyTones}
            onChange={(keyTones) => {
              change({ keyTones });
            }}
          />
        </span>
        <span />
      </div>
      <div className="audio-row">
        <span className="label">{t('app.audio.sounds.ringback')}</span>
        <span>
          <Switch
            label={t('app.audio.sounds.ringback')}
            checked={preferences.ringback}
            onChange={(ringback) => {
              change({ ringback });
            }}
          />
        </span>
        <span />
      </div>
      <div className="audio-row">
        <span className="label">{t('app.audio.sounds.ringtone')}</span>
        <span>
          <Switch
            label={t('app.audio.sounds.ringtone')}
            checked={preferences.ringtone}
            onChange={(ringtone) => {
              change({ ringtone });
            }}
          />
        </span>
        <span />
      </div>
      <div className="audio-row">
        <label className="label" htmlFor="sounds-region">
          {t('app.audio.sounds.region')}
        </label>
        <Select
          id="sounds-region"
          value={preferences.region}
          disabled={!preferences.ringback}
          options={RINGBACK_REGIONS.map((region) => ({
            value: region,
            label: t(REGION_KEYS[region]),
          }))}
          onChange={(value) => {
            const region = RINGBACK_REGIONS.find((known) => known === value);
            if (region !== undefined) {
              change({ region });
            }
          }}
        />
        <span />
      </div>
      <p className="hint">{t('app.audio.sounds.hint')}</p>
    </section>
  );
}
