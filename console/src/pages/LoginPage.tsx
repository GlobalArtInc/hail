import { useEffect, useRef, useState } from 'react';
import type { SyntheticEvent } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { isApiError } from '../api/errors';
import { useApi } from '../app/ApiProvider';
import { apiMode } from '../app/config';
import { useSessionContext } from '../app/SessionProvider';
import { Button } from '../components/Button';
import { Banner, DevBanner } from '../components/Display';
import { BrandMark, Icon } from '../components/Icon';
import { SecretField, readSecret } from '../components/SecretField';
import { TextField } from '../components/TextField';
import { usePageTitle } from '../hooks/usePageTitle';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import { DEFAULT_MIN_PASSWORD_LENGTH } from '../validation/rules';

type LoginView = 'default' | 'error' | 'locked' | 'change' | 'loading' | 'unavailable' | 'unsafe';

const VIEWS: readonly LoginView[] = [
  'default',
  'error',
  'locked',
  'change',
  'loading',
  'unavailable',
  'unsafe',
];

interface LocationState {
  from?: string;
  expired?: boolean;
}

function isConsolePath(path: string): boolean {
  return path.startsWith('/') && !path.startsWith('//') && !path.includes('\\');
}

function readLocationState(state: unknown): LocationState {
  if (typeof state !== 'object' || state === null) {
    return {};
  }
  const from = 'from' in state && typeof state.from === 'string' ? state.from : '';
  return {
    ...(isConsolePath(from) ? { from } : {}),
    expired: 'expired' in state && state.expired === true,
  };
}

function presetView(): LoginView {
  if (apiMode !== 'mock') {
    return 'default';
  }
  const requested = new URLSearchParams(window.location.search).get('state');
  return VIEWS.find((view) => view === requested) ?? 'default';
}

export function LoginPage() {
  usePageTitle(t('console.login.submit'));
  const api = useApi();
  const { establish } = useSessionContext();
  const navigate = useNavigate();
  const location = useLocation();
  const info = useResource('sign-in-info', () => api.getSignInInfo());
  const [view, setView] = useState<LoginView>(presetView);
  const [username, setUsername] = useState('');
  const passwordRef = useRef<HTMLInputElement>(null);
  const newPasswordRef = useRef<HTMLInputElement>(null);
  const repeatRef = useRef<HTMLInputElement>(null);
  const temporaryPassword = useRef('');
  const [newLength, setNewLength] = useState(0);
  const [differs, setDiffers] = useState(false);
  const [mismatch, setMismatch] = useState(false);
  const [lockMinutes, setLockMinutes] = useState(15);
  const [missing, setMissing] = useState<readonly ('username' | 'password')[]>([]);

  const locationState = readLocationState(location.state);
  const destination = locationState.from ?? '/';
  const expired = locationState.expired === true;
  const organisation = info.data?.organisation_name ?? '';
  const redirectMode = api.signInMode === 'redirect';

  const finish = (): void => {
    void navigate(destination, { replace: true });
  };

  const fail = (error: unknown): void => {
    if (isApiError(error)) {
      if (error.code === 'invalid_credentials') {
        setView('error');
        return;
      }
      if (error.code === 'rate_limited') {
        setLockMinutes(Math.max(1, Math.ceil((error.problem.retry_after_seconds ?? 900) / 60)));
        setView('locked');
        return;
      }
      if (error.code === 'password_change_required') {
        setView('change');
        return;
      }
      if (error.code === 'unsafe_sign_in_url') {
        setView('unsafe');
        return;
      }
    }
    setView('unavailable');
  };

  const submit = (event: SyntheticEvent): void => {
    event.preventDefault();
    const password = readSecret(passwordRef.current);
    const empty: ('username' | 'password')[] = [];
    if (!redirectMode && username.trim() === '') {
      empty.push('username');
    }
    if (!redirectMode && password === '') {
      empty.push('password');
    }
    setMissing(empty);
    if (empty.length > 0) {
      return;
    }
    setView('loading');
    temporaryPassword.current = password;
    const attempt = redirectMode ? api.redirectToSignIn() : api.signIn({ username, password });
    attempt.then((session) => {
      if (session !== null) {
        establish(session);
        finish();
      }
    }, fail);
  };

  useEffect(() => {
    const restored = (event: PageTransitionEvent): void => {
      if (event.persisted) {
        setView('default');
      }
    };
    window.addEventListener('pageshow', restored);
    return () => {
      window.removeEventListener('pageshow', restored);
    };
  }, []);

  const lengthOk = newLength >= DEFAULT_MIN_PASSWORD_LENGTH;

  const newPasswordChanged = (value: string): void => {
    setNewLength(value.length);
    setDiffers(value !== '' && value !== temporaryPassword.current);
  };

  const submitChange = (event: SyntheticEvent): void => {
    event.preventDefault();
    const next = readSecret(newPasswordRef.current);
    if (next !== readSecret(repeatRef.current)) {
      setMismatch(true);
      return;
    }
    setMismatch(false);
    api
      .changeInitialPassword({ username, password: temporaryPassword.current, new_password: next })
      .then((session) => {
        establish(session);
        finish();
      }, fail);
  };

  const changing = view === 'change';

  return (
    <div className="auth-page">
      {info.data?.dev_mode === true ? <DevBanner /> : null}
      <main className="auth-main" id="main">
        <div className="card auth-card">
          <header>
            <BrandMark size={36} />
            {info.data === null ? null : (
              <span className="chip">
                <Icon name="lock" size="sm" />
                <span className="mono">{info.data.server_address}</span>
              </span>
            )}
            <h1>
              {changing
                ? t('console.login.change.title')
                : t('console.login.title', { organisation })}
            </h1>
            <p className="org">
              {changing ? t('console.login.change.subtitle') : t('console.login.subtitle')}
            </p>
          </header>
          {expired && view === 'default' ? (
            <Banner tone="info" role="status">
              <span>{t('console.common.session_expired')}</span>
            </Banner>
          ) : null}
          {view === 'error' ? (
            <Banner tone="danger" role="alert">
              <span>{t('console.login.error.invalid')}</span>
            </Banner>
          ) : null}
          {view === 'locked' ? (
            <Banner tone="danger" role="alert" title={t('console.login.error.locked.title')}>
              <span>{t('console.login.error.locked.body', { minutes: lockMinutes })}</span>
            </Banner>
          ) : null}
          {view === 'unavailable' ? (
            <Banner tone="warning" role="alert" title={t('console.login.error.unavailable.title')}>
              <span>{t('console.login.error.unavailable.body')}</span>
            </Banner>
          ) : null}
          {view === 'unsafe' ? (
            <Banner tone="danger" role="alert" title={t('console.login.error.unsafe.title')}>
              <span>{t('console.login.error.unsafe.body')}</span>
            </Banner>
          ) : null}
          {changing ? (
            <form onSubmit={submitChange} noValidate>
              <SecretField
                ref={newPasswordRef}
                label={t('console.login.change.new')}
                onValueChange={newPasswordChanged}
                autoComplete="new-password"
                data-autofocus
              />
              <ul className="pw-rules" aria-label={t('console.login.change.title')}>
                <li className={lengthOk ? 'ok' : undefined}>
                  <Icon name={lengthOk ? 'check' : 'minus'} size="sm" />
                  {t('console.login.change.rule_length', { n: DEFAULT_MIN_PASSWORD_LENGTH })}
                </li>
                <li className={differs ? 'ok' : undefined}>
                  <Icon name={differs ? 'check' : 'minus'} size="sm" />
                  {t('console.login.change.rule_differs')}
                </li>
              </ul>
              <SecretField
                ref={repeatRef}
                label={t('console.login.change.repeat')}
                error={mismatch ? t('console.login.change.mismatch') : undefined}
              />
              <Button type="submit" variant="primary" size="lg" disabled={!lengthOk || !differs}>
                {t('console.login.change.submit')}
              </Button>
            </form>
          ) : (
            <form onSubmit={submit} noValidate>
              {redirectMode ? (
                <>
                  <p className="hint">{t('console.login.redirect_note')}</p>
                  <Button type="submit" variant="primary" size="lg" busy={view === 'loading'}>
                    {view === 'loading'
                      ? t('console.login.submitting')
                      : t('console.login.continue')}
                  </Button>
                </>
              ) : (
                <>
                  <TextField
                    label={t('console.login.username')}
                    value={username}
                    onChange={(event) => {
                      setUsername(event.target.value);
                    }}
                    autoComplete="username"
                    autoCapitalize="off"
                    spellCheck={false}
                    error={
                      missing.includes('username')
                        ? t('console.login.username.required')
                        : undefined
                    }
                  />
                  <SecretField
                    ref={passwordRef}
                    label={t('console.login.password')}
                    autoComplete="current-password"
                    error={
                      missing.includes('password')
                        ? t('console.login.password.required')
                        : undefined
                    }
                  />
                  <Button type="submit" variant="primary" size="lg" busy={view === 'loading'}>
                    {view === 'loading' ? t('console.login.submitting') : t('console.login.submit')}
                  </Button>
                </>
              )}
            </form>
          )}
        </div>
      </main>
      {info.data?.server_version === null || info.data === null ? null : (
        <footer className="auth-foot">
          {t('console.login.footer', { version: info.data.server_version })}
        </footer>
      )}
    </div>
  );
}
