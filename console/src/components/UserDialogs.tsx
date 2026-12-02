import { useEffect, useRef, useState } from 'react';
import type { Device, PasswordSpec, ResetPasswordResponse, User } from '../api/contract';
import type { ApiError } from '../api/errors';
import { useApi } from '../app/ApiProvider';
import { useAction } from '../hooks/useAction';
import { t } from '../i18n';
import { usePasswordMinLength } from '../hooks/usePasswordMinLength';
import { validateNewPassword } from '../validation/rules';
import { Button } from './Button';
import { Checkbox, Radio } from './Controls';
import { Banner } from './Display';
import { Dialog } from './Dialog';
import { ErrorBanner } from './ErrorBanner';
import { Icon } from './Icon';
import { SecretField, readSecret } from './SecretField';
import { useToast } from './Toast';

export interface DisableUserDialogProps {
  user: User;
  onClose: () => void;
  onDone: () => void;
}

export function DisableUserDialog({ user, onClose, onDone }: DisableUserDialogProps) {
  const api = useApi();
  const toast = useToast();
  const disable = useAction(async () => api.disableUser(user.id));
  const confirm = (): void => {
    void disable.run().then((result) => {
      if (result !== undefined) {
        toast.show(t('console.users.disabled'));
        onDone();
      }
    });
  };
  return (
    <Dialog
      role="alertdialog"
      danger
      title={t('console.user.disable.title', { name: user.display_name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} data-autofocus>
            {t('console.common.cancel')}
          </Button>
          <Button variant="danger" busy={disable.busy} onClick={confirm}>
            {t('console.user.disable')}
          </Button>
        </>
      }
    >
      <p>{t('console.user.disable.body', { name: user.display_name, count: user.device_count })}</p>
      <Banner tone="warning">
        <span>{t('console.user.disable.pbx_note')}</span>
      </Banner>
      <p className="hint">{t('console.user.disable.reversible')}</p>
      {disable.error === null ? null : (
        <ErrorBanner
          error={disable.error}
          title={t('console.user.disable.title', { name: user.display_name })}
        />
      )}
    </Dialog>
  );
}

export interface ResetPasswordDialogProps {
  user: User;
  onClose: () => void;
  onDone: (result: ResetPasswordResponse) => void;
}

export function ResetPasswordDialog({ user, onClose, onDone }: ResetPasswordDialogProps) {
  const api = useApi();
  const [mode, setMode] = useState<'generate' | 'set'>('generate');
  const valueRef = useRef<HTMLInputElement>(null);
  const [signOut, setSignOut] = useState(true);
  const [tooShort, setTooShort] = useState(false);
  const minLength = usePasswordMinLength();
  const reset = useAction(async (password: PasswordSpec) =>
    api.resetUserPassword(user.id, {
      password,
      must_change: true,
      sign_out_devices: signOut,
    }),
  );
  const serverTooShort =
    reset.error?.fieldErrors.some((error) => error.field.startsWith('password')) === true;
  const submit = (): void => {
    const value = readSecret(valueRef.current);
    const invalid = mode === 'set' && validateNewPassword(value, minLength) !== null;
    setTooShort(invalid);
    if (invalid) {
      return;
    }
    void reset
      .run(mode === 'generate' ? { mode: 'generate' } : { mode: 'set', value })
      .then((result) => {
        if (result !== undefined) {
          onDone(result);
        }
      });
  };
  return (
    <Dialog
      title={t('console.user.reset.title', { name: user.display_name })}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <Button onClick={onClose}>{t('console.common.cancel')}</Button>
          <Button type="submit" variant="primary" busy={reset.busy}>
            {t('console.user.reset.submit')}
          </Button>
        </>
      }
    >
      <Radio
        name="reset-mode"
        label={t('console.users.field.password.generate')}
        checked={mode === 'generate'}
        onSelect={() => {
          setMode('generate');
        }}
        data-autofocus
      />
      <Radio
        name="reset-mode"
        label={t('console.users.field.password.set')}
        checked={mode === 'set'}
        onSelect={() => {
          setMode('set');
        }}
      />
      {mode === 'set' ? (
        <SecretField
          ref={valueRef}
          label={t('console.users.field.password.input')}
          hint={t('console.users.field.password.min', { n: minLength })}
          error={
            tooShort || serverTooShort
              ? t('console.users.field.password.length', { n: minLength })
              : undefined
          }
        />
      ) : null}
      <Checkbox
        label={t('console.user.reset.sign_out')}
        checked={signOut}
        onCheckedChange={setSignOut}
      />
      <p className="hint">{t('console.users.field.password.hint')}</p>
      {reset.error === null ? null : (
        <ErrorBanner
          error={reset.error}
          title={t('console.user.reset.title', { name: user.display_name })}
        />
      )}
    </Dialog>
  );
}

export interface OneTimePasswordDialogProps {
  name: string;
  password: string;
  onClose: () => void;
}

export function OneTimePasswordDialog({ name, password, onClose }: OneTimePasswordDialogProps) {
  const [copied, setCopied] = useState(false);
  const [copyFailed, setCopyFailed] = useState(false);
  const [saved, setSaved] = useState(false);
  const fieldRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (fieldRef.current !== null) {
      fieldRef.current.value = password;
    }
  }, [password]);
  const copy = (): void => {
    navigator.clipboard.writeText(password).then(
      () => {
        setCopied(true);
      },
      () => {
        setCopyFailed(true);
      },
    );
  };
  return (
    <Dialog
      title={t('console.user.reset.done.title')}
      onClose={onClose}
      dismissible={saved}
      footer={
        <Button variant="primary" onClick={onClose} disabled={!saved}>
          {t('console.common.done')}
        </Button>
      }
    >
      <p>{t('console.user.reset.done.body', { name })}</p>
      <div className="input-group">
        <input
          ref={fieldRef}
          className="input input-mono"
          readOnly
          autoComplete="off"
          spellCheck={false}
          aria-label={t('console.user.reset.done.field')}
          data-autofocus
        />
        <Button onClick={copy}>
          <Icon name={copied ? 'check' : 'copy'} size="sm" />
          {t('console.common.copy')}
        </Button>
      </div>
      <p aria-live="polite" className="hint">
        {copied ? t('console.common.copied') : ''}
        {copyFailed ? t('console.common.copy_failed') : ''}
      </p>
      <Checkbox
        label={t('console.user.reset.done.confirm')}
        checked={saved}
        onCheckedChange={setSaved}
      />
    </Dialog>
  );
}

export interface RevokeDeviceDialogProps {
  device: Device;
  onClose: () => void;
  onDone: (device: Device) => void;
}

export function deviceName(device: Device): string {
  return device.model ?? t('console.devices.unnamed');
}

export function RevokeDeviceDialog({ device, onClose, onDone }: RevokeDeviceDialogProps) {
  const api = useApi();
  const revoke = useAction(async () => api.revokeDevice(device.id));
  const confirm = (): void => {
    void revoke.run().then((result) => {
      if (result !== undefined) {
        onDone(result);
      }
    });
  };
  const error: ApiError | null = revoke.error;
  return (
    <Dialog
      role="alertdialog"
      danger
      title={t('console.devices.revoke.title', {
        device: deviceName(device),
        name: device.user.display_name,
      })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} data-autofocus>
            {t('console.common.cancel')}
          </Button>
          <Button variant="danger" busy={revoke.busy} onClick={confirm}>
            {t('console.devices.revoke.submit')}
          </Button>
        </>
      }
    >
      <ul className="grid-gap-2 bullet-list">
        <li>{t('console.devices.revoke.point1')}</li>
        <li>{t('console.devices.revoke.point2')}</li>
        <li>{t('console.devices.revoke.point3', { name: device.user.display_name })}</li>
      </ul>
      <Banner tone="warning">
        <span>{t('console.user.disable.pbx_note')}</span>
      </Banner>
      {error === null ? null : (
        <ErrorBanner error={error} title={t('console.devices.revoke.submit')} />
      )}
    </Dialog>
  );
}
