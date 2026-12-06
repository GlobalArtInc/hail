import { useState } from 'react';
import type { AuthMethod, FieldError, PasswordSettings } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { authorizePath } from '../app/config';
import { Button } from '../components/Button';
import { Switch } from '../components/Controls';
import { Banner, CardSkeleton, ErrorState, PageHead } from '../components/Display';
import { ErrorBanner } from '../components/ErrorBanner';
import { messagesFor } from '../components/fieldErrors';
import type { FieldMessages } from '../components/fieldErrors';
import { Icon } from '../components/Icon';
import { Card } from '../components/Panels';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import { useAction } from '../hooks/useAction';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { validatePasswordSettings, validateRequired } from '../validation/rules';

const MESSAGES: FieldMessages = {
  label: 'console.methods.field.label.required',
  'settings.min_length': 'console.methods.field.min_length.invalid',
  'settings.lockout_after': 'console.methods.field.lockout_after.invalid',
  'settings.lockout_minutes': 'console.methods.field.lockout_minutes.invalid',
};

interface SettingsFormProps {
  method: AuthMethod;
  settings: PasswordSettings;
  onSaved: () => void;
}

function SettingsForm({ method, settings: current, onSaved }: SettingsFormProps) {
  const api = useApi();
  const toast = useToast();
  const [label, setLabel] = useState(method.label);
  const [minLength, setMinLength] = useState(String(current.min_length));
  const [lockAfter, setLockAfter] = useState(String(current.lockout_after));
  const [lockMinutes, setLockMinutes] = useState(String(current.lockout_minutes));
  const [errors, setErrors] = useState<FieldError[]>([]);
  const save = useAction(api.updateAuthMethod.bind(api));

  const settings = {
    min_length: Number(minLength),
    lockout_after: Number(lockAfter),
    lockout_minutes: Number(lockMinutes),
  };

  const submit = (): void => {
    const local = [validateRequired(label, 'label'), ...validatePasswordSettings(settings)].filter(
      (error): error is FieldError => error !== null,
    );
    setErrors(local);
    if (local.length > 0) {
      return;
    }
    void save.run(method.id, { label: label.trim(), settings }, method.etag).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.methods.saved'));
        onSaved();
      }
    });
  };

  const messages = messagesFor([...errors, ...(save.error?.fieldErrors ?? [])], MESSAGES);
  const reset = (): void => {
    setLabel(method.label);
    setMinLength(String(current.min_length));
    setLockAfter(String(current.lockout_after));
    setLockMinutes(String(current.lockout_minutes));
    setErrors([]);
    save.clear();
  };

  return (
    <form
      className="card"
      id="m-pw"
      aria-labelledby="m-pw-h"
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="card-head">
        <h2 id="m-pw-h">{t('console.methods.password.settings')}</h2>
      </div>
      <div className="card-body stack">
        <TextField
          className="max-w-360"
          label={t('console.methods.field.label')}
          hint={t('console.methods.field.label.hint')}
          value={label}
          error={messages.label}
          onChange={(event) => {
            setLabel(event.target.value);
          }}
        />
        <div className="field-row max-w-560">
          <TextField
            className="num"
            inputMode="numeric"
            label={t('console.methods.field.min_length')}
            value={minLength}
            error={messages['settings.min_length']}
            onChange={(event) => {
              setMinLength(event.target.value);
            }}
          />
          <TextField
            className="num"
            inputMode="numeric"
            label={t('console.methods.field.lockout_after')}
            value={lockAfter}
            error={messages['settings.lockout_after']}
            onChange={(event) => {
              setLockAfter(event.target.value);
            }}
          />
        </div>
        <TextField
          className="num max-w-180"
          inputMode="numeric"
          label={t('console.methods.field.lockout_minutes')}
          hint={t('console.methods.field.lockout.hint')}
          value={lockMinutes}
          error={messages['settings.lockout_minutes']}
          onChange={(event) => {
            setLockMinutes(event.target.value);
          }}
        />
        <p className="hint">
          {t('console.methods.hosted_page')} <a href={authorizePath}>{authorizePath}</a>
        </p>
        {save.error !== null && save.error.fieldErrors.length === 0 ? (
          <ErrorBanner
            error={save.error}
            title={t('console.methods.password.settings')}
            onReload={onSaved}
          />
        ) : null}
      </div>
      <div className="form-foot">
        <Button onClick={reset}>{t('console.common.cancel')}</Button>
        <Button type="submit" variant="primary" busy={save.busy}>
          {t('console.common.save')}
        </Button>
      </div>
    </form>
  );
}

interface MethodRowProps {
  method: AuthMethod;
  isLastEnabled: boolean;
  onToggled: () => void;
}

function MethodRow({ method, isLastEnabled, onToggled }: MethodRowProps) {
  const api = useApi();
  const toast = useToast();
  const toggle = useAction(api.updateAuthMethod.bind(api));
  return (
    <li className="method">
      <span className="muted">
        <Icon name="grip" />
      </span>
      <span className="method-icon">
        <Icon name="key" />
      </span>
      <div className="method-body">
        <strong>{t('console.methods.password.name')}</strong>
        <span>
          {t('console.methods.password.summary', {
            label: method.label,
            id: method.id,
            count: method.user_count,
          })}
        </span>
        {toggle.error === null ? null : (
          <ErrorBanner
            error={toggle.error}
            title={t('console.methods.last_error')}
            onReload={onToggled}
          />
        )}
      </div>
      <div className="row">
        <a
          className="btn btn-sm"
          href="#m-pw"
          onClick={(event) => {
            event.preventDefault();
            document.getElementById('m-pw')?.scrollIntoView({ block: 'start' });
            document.getElementById('m-pw')?.querySelector<HTMLElement>('input')?.focus();
          }}
        >
          {t('console.methods.configure')}
        </a>
        <Switch
          hideLabel
          label={t('console.methods.enabled')}
          checked={method.enabled}
          disabled={isLastEnabled || toggle.busy}
          aria-describedby="m-last"
          onCheckedChange={(checked) => {
            void toggle.run(method.id, { enabled: checked }, method.etag).then((result) => {
              if (result !== undefined) {
                toast.show(t('console.methods.saved'));
                onToggled();
              }
            });
          }}
        />
      </div>
    </li>
  );
}

export function MethodsPage() {
  usePageTitle(t('console.methods.title'));
  const api = useApi();
  const methods = useResource('methods', () => api.listAuthMethods());
  const items = methods.data?.items ?? [];
  const enabledCount = items.filter((method) => method.enabled).length;
  const password = items.find((method) => method.type === 'password');

  return (
    <>
      <PageHead title={t('console.methods.title')} description={t('console.methods.description')} />
      {methods.data === null ? (
        methods.status === 'error' ? (
          <ErrorState
            title={t('console.methods.error.title')}
            error={methods.error}
            onRetry={methods.reload}
          />
        ) : (
          <CardSkeleton label={t('console.methods.loading')} />
        )
      ) : (
        <>
          {enabledCount === 0 ? (
            <Banner
              tone="danger"
              role="alert"
              title={t('console.methods.none.title')}
              className="mb-4"
            >
              <span>{t('console.methods.none.body')}</span>
            </Banner>
          ) : null}
          <div className="stack">
            <Card
              title={t('console.methods.list')}
              actions={
                <Button size="sm" icon="plus" disabled aria-describedby="m-more">
                  {t('console.methods.add')}
                </Button>
              }
            >
              <ol>
                {items.map((method) => (
                  <MethodRow
                    key={`${method.id}|${method.etag}`}
                    method={method}
                    isLastEnabled={method.enabled && enabledCount === 1}
                    onToggled={methods.reload}
                  />
                ))}
                <li className="method placeholder">
                  <span />
                  <span className="method-icon">
                    <Icon name="plus" />
                  </span>
                  <div className="method-body">
                    <strong>{t('console.methods.more.title')}</strong>
                    <span id="m-more">{t('console.methods.more.body')}</span>
                  </div>
                  <span />
                </li>
              </ol>
              <p className="hint sub-card" id="m-last">
                {t('console.methods.last_hint')}
              </p>
            </Card>
            {password?.settings == null ? null : (
              <SettingsForm
                key={password.etag}
                method={password}
                settings={password.settings}
                onSaved={methods.reload}
              />
            )}
          </div>
        </>
      )}
    </>
  );
}
