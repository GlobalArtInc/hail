import { useState } from 'react';
import { Banner } from '../../design';
import { LOCALE_NAMES, SUPPORTED_LOCALES } from '../../i18n';
import type { LocalePreference } from '../../i18n';
import { setLocalePreference } from '../../i18n/preference';
import { useLocalePreference, useT } from '../../i18n/react';
import { SettingsFrame } from './SettingsFrame';

interface LanguageChoice {
  readonly value: LocalePreference;
  readonly name: string | null;
}

const CHOICES: readonly LanguageChoice[] = [
  { value: 'system', name: null },
  ...SUPPORTED_LOCALES.map((locale) => ({ value: locale, name: LOCALE_NAMES[locale] })),
];

export function LanguageTab() {
  const t = useT();
  const preference = useLocalePreference();
  const [notSaved, setNotSaved] = useState(false);
  return (
    <SettingsFrame route="settings-language">
      <div className="prefs-detail prefs-wide">
        <fieldset className="choice-list">
          <legend className="label">{t('app.settings.language.label')}</legend>
          {CHOICES.map((choice) => (
            <label key={choice.value} className="check">
              <input
                type="radio"
                name="interface-language"
                value={choice.value}
                checked={choice.value === preference}
                onChange={() => {
                  setNotSaved(!setLocalePreference(choice.value));
                }}
              />
              <span lang={choice.value === 'system' ? undefined : choice.value}>
                {choice.name ?? t('app.settings.language.system')}
              </span>
            </label>
          ))}
        </fieldset>
        <p className="hint">{t('app.settings.language.hint')}</p>
        {notSaved ? (
          <Banner tone="warning" icon="triangle-alert" role="status">
            {t('app.settings.language.not_saved')}
          </Banner>
        ) : null}
      </div>
    </SettingsFrame>
  );
}
