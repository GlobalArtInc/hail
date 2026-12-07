import { useActions, useSnapshot } from '../../backend/react';
import { Banner, Button, Icon, Logo, Spinner } from '../../design';
import { useT } from '../../i18n/react';
import { hrefFor } from '../../router/route';
import { SettingsFrame } from './SettingsFrame';
import { useUnreleasedControls } from './capabilities';

const LICENCE_TEXTS_FILE = 'THIRD_PARTY_LICENSES_DESKTOP.md';

export function AboutTab() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const unreleased = useUnreleasedControls();
  const { update } = snapshot;
  return (
    <SettingsFrame route="settings-about">
      <div className="about">
        <Logo />
        <h2>{t('app.window.main')}</h2>
        <p className="muted num">
          {t('app.about.version', { version: update.currentVersion, core: update.coreVersion })}
        </p>
        {unreleased ? (
          <>
            {update.status === 'up-to-date' ? (
              <>
                <p className="row center">
                  <span className="provision-ok">
                    <Icon name="check" />
                  </span>
                  <span>{t('app.about.up_to_date')}</span>
                </p>
                <Button
                  size="sm"
                  onClick={() => {
                    actions.checkForUpdates();
                  }}
                >
                  {t('app.update.check')}
                </Button>
              </>
            ) : null}
            {update.status === 'checking' ? (
              <p className="row center" role="status">
                <Spinner />
                <span>{t('app.about.checking')}</span>
              </p>
            ) : null}
            {update.status === 'available' ? (
              <Banner
                tone="info"
                icon="download"
                title={t('app.about.available.title', { version: update.availableVersion ?? '' })}
                actions={
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={() => {
                      actions.installUpdate();
                    }}
                  >
                    {t('app.about.install')}
                  </Button>
                }
              >
                {t('app.about.available.body')}
              </Banner>
            ) : null}
            {update.status === 'required' ? (
              <Banner
                tone="danger"
                icon="circle-alert"
                role="alert"
                title={t('app.update.required.title', { version: update.requiredVersion ?? '' })}
                actions={
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={() => {
                      actions.installUpdate();
                    }}
                  >
                    {t('app.update.install')}
                  </Button>
                }
              >
                {t('app.update.required.body')}
              </Banner>
            ) : null}
            {update.managedBy === null ? null : (
              <p className="hint">{t('app.about.managed', { org: update.managedBy })}</p>
            )}
          </>
        ) : null}
        <div className="row about-actions">
          <a className="btn" href={hrefFor('diagnostics')}>
            <Icon name="download" />
            {t('app.about.export')}
          </a>
        </div>
        <p className="hint about-note">{t('app.about.licence')}</p>
        <p className="hint">{t('app.about.licence_texts', { file: LICENCE_TEXTS_FILE })}</p>
      </div>
    </SettingsFrame>
  );
}
