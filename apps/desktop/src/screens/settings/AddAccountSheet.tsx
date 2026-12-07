import { useState } from 'react';
import { useActions } from '../../backend/react';
import { Button, SecretField, Sheet, TextField } from '../../design';
import { useT } from '../../i18n/react';

interface AddAccountSheetProps {
  readonly onClose: () => void;
}

const ADDRESS_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function AddAccountSheet({ onClose }: AddAccountSheetProps) {
  const t = useT();
  const actions = useActions();
  const [address, setAddress] = useState('');
  const [password, setPassword] = useState('');
  const [touched, setTouched] = useState(false);
  const invalid = touched && !ADDRESS_PATTERN.test(address.trim());
  const passwordMissing = touched && password === '';

  const submit = () => {
    setTouched(true);
    const trimmed = address.trim();
    if (ADDRESS_PATTERN.test(trimmed) && password !== '') {
      const at = trimmed.lastIndexOf('@');
      actions.addPersonalAccount({
        label: null,
        displayName: null,
        username: trimmed.slice(0, at),
        authUser: null,
        domain: trimmed.slice(at + 1),
        port: null,
        transport: 'tls',
        encryption: 'required',
        password,
      });
      onClose();
    }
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
      <TextField
        label={t('app.settings.accounts.address')}
        mono
        data-autofocus
        autoComplete="off"
        value={address}
        error={invalid ? t('app.settings.accounts.address.invalid') : undefined}
        onChange={(event) => {
          setAddress(event.target.value);
        }}
      />
      <SecretField
        label={t('app.settings.accounts.password')}
        value={password}
        autoComplete="off"
        error={passwordMissing ? t('app.settings.accounts.password.required') : undefined}
        onChange={(event) => {
          setPassword(event.target.value);
        }}
      />
      <details>
        <summary className="hint">{t('app.settings.accounts.advanced')}</summary>
      </details>
    </Sheet>
  );
}
