import { useSyncExternalStore } from 'react';
import { Button } from '../components/Button';
import { Checkbox } from '../components/Controls';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import type { Scenario } from '../api/mock/MockAdminApi';
import { useApi, useRefreshAll } from './ApiProvider';
import { SCENARIOS, mockControls } from './mockControls';
import { MockAdminApi } from '../api/mock/MockAdminApi';

const SCENARIO_LABELS: Record<Scenario, MessageKey> = {
  default: 'console.dev.panel.scenario.default',
  empty: 'console.dev.panel.scenario.empty',
  loading: 'console.dev.panel.scenario.loading',
  error: 'console.dev.panel.scenario.error',
  save_error: 'console.dev.panel.scenario.save_error',
};

export function DevPanel() {
  const state = useSyncExternalStore(mockControls.subscribe, mockControls.getSnapshot);
  const api = useApi();
  const refreshAll = useRefreshAll();
  return (
    <details className="dev-panel">
      <summary>{t('console.dev.panel.title')}</summary>
      <div className="dev-panel-body">
        <fieldset>
          <legend>{t('console.dev.panel.scenario')}</legend>
          {SCENARIOS.map((scenario) => (
            <label className="check" key={scenario}>
              <input
                type="radio"
                name="dev-scenario"
                checked={state.scenario === scenario}
                onChange={() => {
                  mockControls.setScenario(scenario);
                  refreshAll();
                }}
              />
              <span>{t(SCENARIO_LABELS[scenario])}</span>
            </label>
          ))}
        </fieldset>
        <Checkbox
          label={t('console.dev.panel.dev_mode')}
          checked={state.devMode}
          onCheckedChange={(checked) => {
            mockControls.setDevMode(checked);
            refreshAll();
          }}
        />
        <Button
          size="sm"
          onClick={() => {
            if (api instanceof MockAdminApi) {
              api.reset();
            }
            refreshAll();
          }}
        >
          {t('console.dev.panel.reset')}
        </Button>
        <p className="dev-panel-note">{t('console.dev.panel.note')}</p>
      </div>
    </details>
  );
}
