import { useSnapshot } from '../../backend/react';
import { DevBadge, Icon, IconButton, StatusDot } from '../../design';
import type { IconName } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { useNavigate } from '../../router/route';
import { ACCOUNT_STATUS_KEYS, dotFor, summarize } from '../../shell/status';
import type { RegistrationSummary } from '../../shell/status';
import { useDevT } from './i18n';

interface SummaryView {
  readonly icon: IconName;
  readonly head: TranslationKey;
  readonly headIcon: IconName | null;
  readonly dot: 'success' | 'danger' | null;
}

const VIEWS: Readonly<Record<RegistrationSummary, SummaryView>> = {
  registered: {
    icon: 'phone-filled',
    head: 'app.status.registered',
    headIcon: null,
    dot: 'success',
  },
  registering: { icon: 'phone', head: 'app.status.registering', headIcon: null, dot: null },
  unregistered: { icon: 'phone', head: 'app.status.unregistered', headIcon: null, dot: 'danger' },
  offline: { icon: 'phone-crossed', head: 'app.status.offline', headIcon: 'wifi-off', dot: null },
  update: { icon: 'phone-dot', head: 'app.status.update', headIcon: 'triangle-alert', dot: null },
};

export function MenuBarPreview() {
  const t = useT();
  const dt = useDevT();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const summary = summarize(snapshot);
  const view = VIEWS[summary];
  return (
    <div className="menubar-preview-page">
      <div className="win-bar">
        <IconButton
          icon="arrow-left"
          label={t('app.back')}
          onClick={() => {
            navigate('keypad');
          }}
        />
        <span className="win-title">{dt('devtools.menubar.title')}</span>
      </div>
      <div className="menubar-preview">
        <div className="menubar">
          <b>{t('app.window.main')}</b>
          <span>{t('app.menu.edit')}</span>
          <span>{t('app.menu.call')}</span>
          <span>{t('app.menu.window')}</span>
          <span>{t('app.menu.help')}</span>
          <span className="status">
            <Icon name="wifi" />
            <span className="status-item" role="img" aria-label={t('app.status.menu')}>
              <Icon name={view.icon} />
              {snapshot.devMode ? <DevBadge /> : null}
            </span>
          </span>
        </div>
        <div className="nsmenu" role="menu" aria-label={t('app.status.menu')}>
          <div className="mi head" role="menuitem">
            {view.dot === null ? null : <StatusDot tone={view.dot} />}
            {view.headIcon === null ? null : <Icon name={view.headIcon} />}
            <span>{t(view.head)}</span>
          </div>
          {snapshot.accounts.map((account) => (
            <div className="mi info" role="menuitem" key={account.id}>
              <StatusDot tone={dotFor(account)} />
              {account.label}
              <small>{t(ACCOUNT_STATUS_KEYS[account.status])}</small>
            </div>
          ))}
          {snapshot.devMode ? (
            <div className="mi info" role="menuitem">
              <Icon name="triangle-alert" />
              <span>{t('app.dev.menu')}</span>
            </div>
          ) : null}
          {summary === 'unregistered' ? (
            <div className="mi" role="menuitem">
              <span>{t('app.status.retry')}</span>
            </div>
          ) : null}
          {summary === 'update' ? (
            <div className="mi" role="menuitem">
              <span>{t('app.status.install', { version: '1.2.0' })}</span>
            </div>
          ) : null}
          <hr />
          <div className="mi" role="menuitem">
            <span>{t('app.menu.new_call')}</span>
            <span className="k">{'⌘N'}</span>
          </div>
          <div className="mi" role="menuitemcheckbox" aria-checked={snapshot.settings.doNotDisturb}>
            <span className="chk">
              {snapshot.settings.doNotDisturb ? <Icon name="check" size="sm" /> : null}
            </span>
            <span>{t('app.dnd')}</span>
          </div>
          <hr />
          <div className="mi" role="menuitem">
            <span>{t('app.menu.open')}</span>
            <span className="k">{'⌘0'}</span>
          </div>
          <div className="mi" role="menuitem">
            <span>{t('app.menu.diagnostics')}</span>
          </div>
          <div className="mi" role="menuitem">
            <span>{t('app.menu.settings')}</span>
            <span className="k">{'⌘,'}</span>
          </div>
          <hr />
          {snapshot.user === null ? null : (
            <div className="mi info" role="menuitem">
              <span>{t('app.menu.signed_in', { server: snapshot.user.server })}</span>
            </div>
          )}
          <div className="mi" role="menuitem">
            <span>{t('app.menu.quit')}</span>
            <span className="k">{'⌘Q'}</span>
          </div>
        </div>
      </div>
      <ul className="legend menubar-legend">
        <li>
          <Icon name="phone-filled" size="lg" />
          <span>{t('app.status.legend.ok')}</span>
        </li>
        <li>
          <Icon name="phone" size="lg" />
          <span>{t('app.status.legend.unregistered')}</span>
        </li>
        <li>
          <Icon name="phone-crossed" size="lg" />
          <span>{t('app.status.legend.offline')}</span>
        </li>
        <li>
          <Icon name="phone-dot" size="lg" />
          <span>{t('app.status.legend.update')}</span>
        </li>
      </ul>
    </div>
  );
}
