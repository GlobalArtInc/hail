import { Fragment } from 'react';
import type { Account, DiagnosticsState } from '../../backend/types';
import { useT } from '../../i18n/react';
import { failureLabelKey } from '../../shell/status';

interface NetworkCardsProps {
  readonly diagnostics: DiagnosticsState;
  readonly accounts: readonly Account[];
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

export function NetworkCards({ diagnostics, accounts, version, coreVersion }: NetworkCardsProps) {
  const t = useT();
  const failed = accounts.filter((account) => account.status === 'failed');
  const failedIds = new Set(failed.map((account) => account.id));
  const reported = diagnostics.registrations.filter(
    (registration) => !failedIds.has(registration.accountId),
  );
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
        {reported.length === 0 && failed.length === 0 ? (
          <p className="muted">{t('app.diag.not_reported')}</p>
        ) : (
          <dl className="dl">
            {reported.map((registration) => (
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
            {failed.map((account) => (
              <Fragment key={`failed:${account.id}`}>
                <dt>{account.label}</dt>
                <dd>
                  {t(failureLabelKey(account))}
                  {account.registrationFailure?.text == null
                    ? ''
                    : ` (${account.registrationFailure.text})`}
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
