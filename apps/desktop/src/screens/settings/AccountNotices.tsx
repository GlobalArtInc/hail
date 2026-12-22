import { useActions } from '../../backend/react';
import type { Account } from '../../backend/types';
import { Banner, Button } from '../../design';
import { useT } from '../../i18n/react';
import { RegistrationFailureText } from '../../shell/RegistrationFailureText';

interface RegistrationNoticeProps {
  readonly account: Account;
}

export function RegistrationNotice({ account }: RegistrationNoticeProps) {
  const t = useT();
  const actions = useActions();
  if (account.status !== 'failed') {
    return null;
  }
  return (
    <Banner
      tone="danger"
      icon="circle-alert"
      role="alert"
      title={t('app.account.failed')}
      actions={
        <Button
          size="sm"
          onClick={() => {
            actions.retryRegistration();
          }}
        >
          {t('app.retry')}
        </Button>
      }
    >
      <RegistrationFailureText failure={account.registrationFailure} />
    </Banner>
  );
}
