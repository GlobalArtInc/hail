import { useSnapshot } from '../../backend/react';
import { partyLabel } from '../../backend/party';
import { DevBanner, EmptyState, IconButton } from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';
import { ErrorBanner } from '../../shell/ErrorBanner';
import { CallSection } from './CallSection';
import { ExportCard } from './ExportCard';
import { NetworkCards } from './NetworkCards';

export function DiagnosticsScreen() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const navigate = useNavigate();
  const { diagnostics } = snapshot;
  const call = snapshot.calls.find((entry) => entry.id === snapshot.focusedCallId);
  const live = call !== undefined && call.phase !== 'ringing' ? call : null;
  const account = snapshot.accounts.find((entry) => entry.id === live?.accountId);

  return (
    <div className="settings-shell">
      <div className="win-bar" data-tauri-drag-region>
        <span className="titlebar-lead">
          <IconButton
            icon="arrow-left"
            label={t('app.back')}
            onClick={() => {
              navigate('keypad');
            }}
          />
        </span>
        <span className="win-title">{t('app.diag.title')}</span>
      </div>
      {snapshot.devMode ? <DevBanner /> : null}
      <ErrorBanner />
      <div className="diag">
        <ExportCard />
        {live === null ? (
          <div className="card">
            <div className="diag-empty">
              <EmptyState
                icon="activity"
                title={t('app.diag.idle.title')}
                body={t('app.diag.idle.body')}
              />
            </div>
          </div>
        ) : (
          <CallSection
            call={live}
            partyName={partyLabel(live.party)}
            accountLabel={account?.label ?? ''}
            stats={diagnostics.reported[live.id] ?? null}
            lossSeries={diagnostics.lossSeries}
            jitterSeries={diagnostics.jitterSeries}
            t={t}
            locale={locale}
          />
        )}
        <NetworkCards
          diagnostics={diagnostics}
          accounts={snapshot.accounts}
          version={snapshot.update.currentVersion}
          coreVersion={snapshot.update.coreVersion}
        />
      </div>
    </div>
  );
}
