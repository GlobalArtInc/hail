import { Fragment } from 'react';
import type { DiagnosticsState } from '../../backend/types';
import { useT } from '../../i18n/react';

interface NetworkCardsProps {
  readonly diagnostics: DiagnosticsState;
  readonly version: string;
  readonly coreVersion: string;
}

interface ValueProps {
  readonly value: string;
}

function Value({ value }: ValueProps) {
  const t = useT();
  return value === '' ? (
    <dd className="muted">{t('app.diag.not_reported')}</dd>
  ) : (
    <dd className="mono">{value}</dd>
  );
}

export function NetworkCards({ diagnostics, version, coreVersion }: NetworkCardsProps) {
  const t = useT();
  return (
    <>
      {version === '' && coreVersion === '' ? null : (
        <section className="card card-pad stack stack-small">
          <h3 className="section-title">{t('app.diag.app')}</h3>
          <dl className="dl">
            {version === '' ? null : (
              <>
                <dt>{t('app.diag.version')}</dt>
                <dd className="mono">{version}</dd>
              </>
            )}
            {coreVersion === '' ? null : (
              <>
                <dt>{t('app.diag.core')}</dt>
                <dd className="mono">{coreVersion}</dd>
              </>
            )}
          </dl>
        </section>
      )}
      <section className="card card-pad stack stack-small">
        <h3 className="section-title">{t('app.diag.registrations')}</h3>
        {diagnostics.registrations.length === 0 ? (
          <p className="muted">{t('app.diag.not_reported')}</p>
        ) : (
          <dl className="dl">
            {diagnostics.registrations.map((registration) => (
              <Fragment key={registration.accountId}>
                <dt>{registration.label}</dt>
                <dd>
                  {registration.registered
                    ? t('app.diag.reg.ok', {
                        transport: t('app.transport.tls'),
                        minutes: registration.renewsInMinutes,
                      })
                    : t('app.account.failed')}
                </dd>
              </Fragment>
            ))}
          </dl>
        )}
      </section>
      <section className="card card-pad stack stack-small">
        <h3 className="section-title">{t('app.diag.network')}</h3>
        <dl className="dl">
          <dt>{t('app.diag.local')}</dt>
          <Value value={diagnostics.localAddress} />
          <dt>{t('app.diag.public')}</dt>
          <Value value={diagnostics.publicAddress} />
        </dl>
      </section>
    </>
  );
}
