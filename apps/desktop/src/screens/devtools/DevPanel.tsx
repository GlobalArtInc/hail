import { useDevControls, useSnapshot } from '../../backend/react';
import type { DevScenarioGroup, ThemePreference } from '../../backend/types';
import { Checkbox } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { hrefFor } from '../../router/route';
import { useTheme } from '../../theme/ThemeProvider';
import { SCENARIO_KEYS, SIGN_IN_STEP_KEYS } from './labels';

interface ThemeChoice {
  readonly value: ThemePreference;
  readonly label: TranslationKey;
}

interface GroupSpec {
  readonly group: DevScenarioGroup;
  readonly label: TranslationKey;
}

const THEMES: readonly ThemeChoice[] = [
  { value: 'system', label: 'devtools.theme.system' },
  { value: 'light', label: 'devtools.theme.light' },
  { value: 'dark', label: 'devtools.theme.dark' },
];

const GROUPS: readonly GroupSpec[] = [
  { group: 'app', label: 'devtools.group.app' },
  { group: 'call', label: 'devtools.group.call' },
  { group: 'diag', label: 'devtools.group.diag' },
  { group: 'data', label: 'devtools.group.data' },
  { group: 'about', label: 'devtools.group.about' },
];

export function DevPanel() {
  const t = useT();
  const dev = useDevControls();
  const snapshot = useSnapshot();
  const theme = useTheme();
  if (dev === null) {
    return null;
  }
  return (
    <details className="dev-panel">
      <summary>{t('devtools.title')}</summary>
      <div className="dev-body">
        <p className="dev-note">{t('devtools.note')}</p>
        <fieldset>
          <legend>{t('devtools.theme')}</legend>
          <div className="dev-choices">
            {THEMES.map((choice) => (
              <button
                key={choice.value}
                type="button"
                aria-pressed={theme.preference === choice.value}
                onClick={() => {
                  theme.setPreference(choice.value);
                }}
              >
                {t(choice.label)}
              </button>
            ))}
          </div>
        </fieldset>
        <Checkbox checked={snapshot.devMode} onChange={dev.setDevMode}>
          {t('devtools.dev_mode')}
        </Checkbox>
        {GROUPS.map((spec) => (
          <fieldset key={spec.group}>
            <legend>{t(spec.label)}</legend>
            <div className="dev-choices">
              {dev.scenarios
                .filter((scenario) => scenario.group === spec.group)
                .map((scenario) => (
                  <button
                    key={scenario.id}
                    type="button"
                    onClick={() => {
                      dev.applyScenario(scenario.id);
                    }}
                  >
                    {t(SCENARIO_KEYS[scenario.id] ?? 'devtools.scenario.ready')}
                  </button>
                ))}
            </div>
          </fieldset>
        ))}
        <fieldset>
          <legend>{t('devtools.group.signin')}</legend>
          <div className="dev-choices">
            {dev.signInSteps.map((step) => (
              <button
                key={step}
                type="button"
                aria-pressed={snapshot.session === 'needs-sign-in' && snapshot.signIn.step === step}
                onClick={() => {
                  dev.jumpToSignInStep(step);
                }}
              >
                {t(SIGN_IN_STEP_KEYS[step])}
              </button>
            ))}
          </div>
        </fieldset>
        <fieldset>
          <legend>{t('devtools.group.screens')}</legend>
          <div className="dev-choices">
            <a className="btn btn-sm" href={hrefFor('incoming')}>
              {t('devtools.screen.incoming')}
            </a>
            <a className="btn btn-sm" href={hrefFor('menubar')}>
              {t('devtools.screen.menubar')}
            </a>
          </div>
        </fieldset>
      </div>
    </details>
  );
}
