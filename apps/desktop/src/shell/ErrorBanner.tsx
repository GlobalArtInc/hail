import { useActions, useSnapshot } from '../backend/react';
import type { BackendErrorCode } from '../backend/types';
import { Banner, Button } from '../design';
import { useT } from '../i18n/react';
import type { TranslationKey } from '../i18n';

interface ErrorText {
  readonly title: TranslationKey;
  readonly body: TranslationKey;
}

const ERROR_TEXT: Readonly<Record<BackendErrorCode, ErrorText>> = {
  'core-failed': { title: 'error.core_failed.title', body: 'error.core_failed.body' },
  'command-failed': { title: 'error.command_failed.title', body: 'error.command_failed.body' },
  'core-event-invalid': {
    title: 'error.core_event_invalid.title',
    body: 'error.core_event_invalid.body',
  },
  'not-available': { title: 'error.not_available.title', body: 'error.not_available.body' },
  'invalid-account': {
    title: 'error.invalid_account.title',
    body: 'error.invalid_account.body',
  },
  'personal-accounts-off': {
    title: 'error.personal_accounts_off.title',
    body: 'error.personal_accounts_off.body',
  },
  'account-unavailable': {
    title: 'error.account_unavailable.title',
    body: 'app.keypad.reason.account_unavailable',
  },
};

export function ErrorBanner() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const error = snapshot.error;
  if (error === null) {
    return null;
  }
  const text = ERROR_TEXT[error.code];
  return (
    <div className="pane-banner">
      <Banner
        tone="danger"
        icon="circle-alert"
        role="alert"
        title={t(text.title)}
        actions={
          <Button
            size="sm"
            onClick={() => {
              actions.dismissError();
            }}
          >
            {t('error.dismiss')}
          </Button>
        }
      >
        {t(text.body)}
      </Banner>
    </div>
  );
}
