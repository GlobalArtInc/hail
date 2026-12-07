import { useState } from 'react';
import { useActions } from '../../backend/react';
import { Button, Sheet } from '../../design';
import { useT } from '../../i18n/react';
import { ManualAccountFields } from './ManualAccountFields';
import { EMPTY_MANUAL_VALUES, checkManual } from './manualDraft';
import type { ManualFormValues } from './manualDraft';

interface AddAccountSheetProps {
  readonly onClose: () => void;
}

export function AddAccountSheet({ onClose }: AddAccountSheetProps) {
  const t = useT();
  const actions = useActions();
  const [values, setValues] = useState<ManualFormValues>(EMPTY_MANUAL_VALUES);
  const [touched, setTouched] = useState(false);

  const submit = () => {
    const check = checkManual(values, null);
    if (check.draft === null) {
      setTouched(true);
      return;
    }
    actions.addPersonalAccount(check.draft);
    onClose();
  };

  return (
    <Sheet
      title={t('app.settings.accounts.add')}
      description={t('app.settings.accounts.add.hint')}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('app.cancel')}</Button>
          <Button variant="primary" type="submit">
            {t('app.settings.accounts.add_submit')}
          </Button>
        </>
      }
    >
      <ManualAccountFields
        values={values}
        problems={touched ? checkManual(values, null).problems : null}
        editing={false}
        row={false}
        collapse
        onChange={setValues}
      />
    </Sheet>
  );
}
