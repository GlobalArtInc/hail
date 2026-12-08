import { useState } from 'react';
import { useActions } from '../../backend/react';
import type { Account, PersonalAccountDetails } from '../../backend/types';
import { Banner, Button, StatusDot } from '../../design';
import { useT } from '../../i18n/react';
import { ACCOUNT_STATUS_KEYS, dotFor } from '../../shell/status';
import { RegistrationNotice } from './AccountNotices';
import { ManualAccountFields } from './ManualAccountFields';
import { checkManual, valuesOf } from './manualDraft';
import type { ManualFormValues } from './manualDraft';

interface ManualAccountEditorProps {
  readonly account: Account;
  readonly details: PersonalAccountDetails;
  readonly viewOnly: boolean;
}

export function ManualAccountEditor({ account, details, viewOnly }: ManualAccountEditorProps) {
  const t = useT();
  const actions = useActions();
  const [values, setValues] = useState<ManualFormValues>(() => valuesOf(account.label, details));
  const [touched, setTouched] = useState(false);
  const check = checkManual(values, details);

  return (
    <form
      className="stack"
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        if (viewOnly) {
          return;
        }
        if (check.draft === null) {
          setTouched(true);
          return;
        }
        actions.updatePersonalAccount(account.id, check.draft);
        setValues({ ...values, password: '' });
        setTouched(false);
      }}
    >
      <h2>{account.label}</h2>
      <RegistrationNotice account={account} />
      {viewOnly ? (
        <Banner tone="info" icon="info">
          {t('app.settings.accounts.view_only')}
        </Banner>
      ) : null}
      <div className="form-rows">
        <span className="label">{t('app.settings.accounts.status')}</span>
        <span className="row">
          <StatusDot tone={dotFor(account)} />
          <span>{t(ACCOUNT_STATUS_KEYS[account.status])}</span>
        </span>
        <ManualAccountFields
          values={values}
          problems={touched ? check.problems : null}
          editing
          row
          collapse={false}
          disabled={viewOnly}
          onChange={setValues}
        />
      </div>
      <div className="row">
        <Button
          variant="danger-ghost"
          onClick={() => {
            actions.removeAccount(account.id);
          }}
        >
          {t('app.settings.accounts.remove')}
        </Button>
        <span className="spacer" />
        {viewOnly ? null : (
          <Button variant="primary" type="submit">
            {t('app.save')}
          </Button>
        )}
      </div>
    </form>
  );
}
