import { useState } from 'react';
import type { ReactNode } from 'react';
import { useNavigate, useParams } from 'react-router';
import type { Dtmf, FieldError, SipServer } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { Button, IconButton, LinkButton } from '../components/Button';
import { SegmentedControl, Switch } from '../components/Controls';
import { CredentialModeChoice } from '../components/CredentialModeChoice';
import { Banner, CardSkeleton, ErrorState } from '../components/Display';
import { Dialog } from '../components/Dialog';
import { ErrorBanner } from '../components/ErrorBanner';
import { messagesFor } from '../components/fieldErrors';
import type { FieldMessages } from '../components/fieldErrors';
import { Icon } from '../components/Icon';
import { Breadcrumb } from '../components/Panels';
import { Select } from '../components/Select';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import { done, useAction, useIdempotentAction } from '../hooks/useAction';
import { usePageTitle } from '../hooks/usePageTitle';
import { useUnsavedChanges } from '../hooks/useUnsavedChanges';
import { parseChoice } from '../hooks/useUrlState';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import { emptyForm, parseForm, toForm } from './sipServerForm';
import type { SipFormState } from './sipServerForm';

const DTMF_MODES: readonly Dtmf[] = ['rfc2833', 'info', 'inband'];

const MESSAGES: FieldMessages = {
  label: 'console.sip.field.label.required',
  'domain:required': 'console.sip.field.domain.required',
  domain: 'console.sip.field.domain.invalid',
  port: 'console.sip.field.port.invalid',
  registrar: 'console.sip.field.registrar.invalid',
  outbound_proxy: 'console.sip.field.outbound_proxy.invalid',
  register_expires: 'console.sip.field.expires.invalid',
  keepalive: 'console.sip.field.keepalive.invalid',
  voicemail_number: 'console.sip.field.voicemail.invalid',
  'nat.urls:required': 'console.sip.field.stun_urls.required',
  'nat.urls': 'console.sip.field.stun_urls.invalid',
};

interface ErrorLink {
  field: string;
  label: MessageKey;
  target: string;
}

const LINKS: Record<string, ErrorLink> = {
  label: { field: 'label', label: 'console.sip.field.label', target: 'sf-label' },
  domain: { field: 'domain', label: 'console.sip.field.domain', target: 'sf-domain' },
  port: { field: 'port', label: 'console.sip.field.port', target: 'sf-port' },
  registrar: { field: 'registrar', label: 'console.sip.field.registrar', target: 'sf-registrar' },
  outbound_proxy: {
    field: 'outbound_proxy',
    label: 'console.sip.field.outbound_proxy',
    target: 'sf-proxy',
  },
  register_expires: {
    field: 'register_expires',
    label: 'console.sip.field.expires',
    target: 'sf-expires',
  },
  keepalive: { field: 'keepalive', label: 'console.sip.field.keepalive', target: 'sf-ka' },
  'nat.urls': { field: 'nat.urls', label: 'console.sip.field.stun_urls', target: 'sf-stun' },
  voicemail_number: {
    field: 'voicemail_number',
    label: 'console.sip.field.voicemail',
    target: 'sf-vm',
  },
};

function linkFor(error: FieldError): ErrorLink | null {
  if (error.field.startsWith('ca_pins.')) {
    const index = error.field.split('.')[1] ?? '0';
    return { field: 'ca_pins', label: 'console.sip.field.ca_pins', target: `sf-pin-${index}` };
  }
  return LINKS[error.field] ?? null;
}

function uniqueLinks(errors: readonly FieldError[]): ErrorLink[] {
  const seen = new Map<string, ErrorLink>();
  for (const error of errors) {
    const link = linkFor(error);
    if (link !== null && !seen.has(link.field)) {
      seen.set(link.field, link);
    }
  }
  return [...seen.values()];
}

interface SectionProps {
  title: string;
  description: string;
  children: ReactNode;
}

function Section({ title, description, children }: SectionProps) {
  return (
    <section className="form-section">
      <div className="form-section-head">
        <h2>{title}</h2>
        <p>{description}</p>
      </div>
      <div className="form-fields">{children}</div>
    </section>
  );
}

interface FieldLabelProps {
  label: string;
  hint: string;
  error?: string | undefined;
  children: ReactNode;
}

function ChoiceField({ label, hint, error, children }: FieldLabelProps) {
  return (
    <div className="field">
      <span className="label" aria-hidden="true">
        {label}
      </span>
      {children}
      <p className="hint">{hint}</p>
      {error === undefined ? null : (
        <p className="error-text">
          <Icon name="circle-alert" size="sm" />
          <span>{error}</span>
        </p>
      )}
    </div>
  );
}

function focusField(id: string): void {
  document.getElementById(id)?.focus();
}

interface SipServerFormProps {
  server: SipServer | null;
  onReload?: (() => void) | undefined;
}

function SipServerForm({ server, onReload }: SipServerFormProps) {
  const api = useApi();
  const navigate = useNavigate();
  const toast = useToast();
  const [initial] = useState<SipFormState>(() => (server === null ? emptyForm() : toForm(server)));
  const [form, setForm] = useState<SipFormState>(initial);
  const guard = useUnsavedChanges(JSON.stringify(form) !== JSON.stringify(initial));
  const [errors, setErrors] = useState<FieldError[]>([]);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const save = useIdempotentAction(async (key, state: SipFormState) => {
    const { fields } = parseForm(state);
    return server === null
      ? api.createSipServer(fields, key)
      : api.updateSipServer(server.id, fields, server.etag);
  });
  const remove = useAction(done(api.deleteSipServer.bind(api)));

  const patch = (changes: Partial<SipFormState>): void => {
    setForm((current) => ({ ...current, ...changes }));
  };

  const submit = (): void => {
    const parsed = parseForm(form);
    setErrors(parsed.errors);
    if (parsed.errors.length > 0) {
      return;
    }
    void save.run(form).then((result) => {
      if (result !== undefined) {
        toast.show(server === null ? t('console.sip.created') : t('console.sip.saved'));
        guard.allowNavigation();
        void navigate('/sip-servers');
      }
    });
  };

  const serverErrors = save.error?.fieldErrors ?? [];
  const allErrors = [...errors, ...serverErrors];
  const messages = messagesFor(allErrors, MESSAGES);
  const links = uniqueLinks(allErrors);
  const pinErrors = new Set(
    allErrors.filter((error) => error.field.startsWith('ca_pins.')).map((error) => error.field),
  );
  const saveFailed = save.error !== null && serverErrors.length === 0;
  const transportOptions = [
    { value: 'auto' as const, label: t('console.sip.transport.auto') },
    { value: 'udp' as const, label: t('console.sip.transport.udp') },
    { value: 'tcp' as const, label: t('console.sip.transport.tcp') },
    { value: 'tls' as const, label: t('console.sip.transport.tls') },
  ];

  return (
    <>
      {saveFailed ? (
        <ErrorBanner
          error={save.error}
          title={t('console.sip.form.save_failed')}
          className="mb-4"
          onReload={onReload}
        />
      ) : null}
      {links.length > 0 ? (
        <Banner
          tone="danger"
          role="alert"
          title={t('console.sip.form.fix_errors', { count: links.length })}
          className="mb-4"
        >
          <span>
            {links.map((link, index) => (
              <span key={link.field}>
                {index > 0 ? ' · ' : null}
                <a
                  href={`#${link.target}`}
                  onClick={(event) => {
                    event.preventDefault();
                    focusField(link.target);
                  }}
                >
                  {t(link.label)}
                </a>
              </span>
            ))}
          </span>
        </Banner>
      ) : null}
      <form
        className="card"
        aria-label={t('console.sip.form.label')}
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <div className="form-grid">
          <Section
            title={t('console.sip.section.general')}
            description={t('console.sip.section.general.desc')}
          >
            <TextField
              id="sf-label"
              label={t('console.sip.field.label')}
              hint={t('console.sip.field.label.hint')}
              value={form.label}
              error={messages.label}
              onChange={(event) => {
                patch({ label: event.target.value });
              }}
            />
            <TextField
              id="sf-domain"
              mono
              label={t('console.sip.field.domain')}
              hint={t('console.sip.field.domain.hint')}
              value={form.domain}
              error={messages.domain}
              autoCapitalize="off"
              spellCheck={false}
              onChange={(event) => {
                patch({ domain: event.target.value });
              }}
            />
            <div className="field-row">
              <TextField
                id="sf-port"
                className="num"
                optional
                inputMode="numeric"
                label={t('console.sip.field.port')}
                hint={t('console.sip.field.port.hint')}
                placeholder={t('console.sip.field.port.placeholder')}
                value={form.port}
                error={messages.port}
                onChange={(event) => {
                  patch({ port: event.target.value });
                }}
              />
              <TextField
                id="sf-registrar"
                mono
                optional
                label={t('console.sip.field.registrar')}
                hint={t('console.sip.field.registrar.hint')}
                value={form.registrar}
                error={messages.registrar}
                onChange={(event) => {
                  patch({ registrar: event.target.value });
                }}
              />
            </div>
          </Section>
          <Section
            title={t('console.sip.section.registration')}
            description={t('console.sip.section.registration.desc')}
          >
            <Switch
              label={t('console.sip.field.register')}
              hint={t('console.sip.field.register.hint')}
              checked={form.register}
              onCheckedChange={(checked) => {
                patch({ register: checked });
              }}
            />
            <TextField
              id="sf-expires"
              className="num max-w-180"
              inputMode="numeric"
              label={t('console.sip.field.expires')}
              hint={t('console.sip.field.expires.hint')}
              value={form.register_expires}
              error={messages.register_expires}
              onChange={(event) => {
                patch({ register_expires: event.target.value });
              }}
            />
            <TextField
              id="sf-proxy"
              mono
              optional
              label={t('console.sip.field.outbound_proxy')}
              hint={t('console.sip.field.outbound_proxy.hint')}
              placeholder="sip:proxy.example.com;transport=tls"
              value={form.outbound_proxy}
              error={messages.outbound_proxy}
              onChange={(event) => {
                patch({ outbound_proxy: event.target.value });
              }}
            />
          </Section>
          <Section
            title={t('console.sip.section.security')}
            description={t('console.sip.section.security.desc')}
          >
            <ChoiceField
              label={t('console.sip.field.transport')}
              hint={t('console.sip.field.transport.hint')}
            >
              <SegmentedControl
                name="sf-transport"
                label={t('console.sip.field.transport')}
                options={transportOptions}
                value={form.transport}
                onValueChange={(value) => {
                  patch({ transport: value });
                }}
              />
            </ChoiceField>
            <ChoiceField
              label={t('console.sip.field.srtp')}
              hint={t('console.sip.field.srtp.hint')}
            >
              <SegmentedControl
                name="sf-srtp"
                label={t('console.sip.field.srtp')}
                options={[
                  { value: 'off', label: t('console.sip.srtp.off') },
                  { value: 'optional', label: t('console.sip.srtp.optional') },
                  { value: 'required', label: t('console.sip.srtp.required') },
                ]}
                value={form.srtp}
                onValueChange={(value) => {
                  patch({ srtp: value });
                }}
              />
            </ChoiceField>
            <div className="field">
              <span className="label" id="sf-pins-label">
                {t('console.sip.field.ca_pins')}{' '}
                <span className="optional">{t('console.common.optional')}</span>
              </span>
              <ul className="pins" id="sf-pins" aria-labelledby="sf-pins-label">
                {form.ca_pins.map((pin, index) => (
                  <li key={index}>
                    <input
                      id={`sf-pin-${String(index)}`}
                      className="input input-mono"
                      aria-label={t('console.sip.field.pin_n', { n: index + 1 })}
                      aria-invalid={pinErrors.has(`ca_pins.${String(index)}`) ? 'true' : undefined}
                      placeholder={t('console.sip.field.pin.placeholder')}
                      value={pin}
                      autoCapitalize="off"
                      spellCheck={false}
                      onChange={(event) => {
                        patch({
                          ca_pins: form.ca_pins.map((existing, position) =>
                            position === index ? event.target.value : existing,
                          ),
                        });
                      }}
                    />
                    <IconButton
                      icon="x"
                      size="md"
                      label={t('console.sip.field.pin_remove')}
                      onClick={() => {
                        patch({
                          ca_pins: form.ca_pins.filter((_, position) => position !== index),
                        });
                      }}
                    />
                  </li>
                ))}
              </ul>
              <Button
                size="sm"
                icon="plus"
                className="justify-self-start"
                onClick={() => {
                  patch({ ca_pins: [...form.ca_pins, ''] });
                }}
              >
                {t('console.sip.field.pin_add')}
              </Button>
              <p className="hint">
                {form.ca_pins.length === 0
                  ? t('console.sip.field.ca_pins.none')
                  : t('console.sip.field.ca_pins.hint')}
              </p>
              {pinErrors.size > 0 ? (
                <p className="error-text">
                  <Icon name="circle-alert" size="sm" />
                  <span>{t('console.sip.field.ca_pins.invalid')}</span>
                </p>
              ) : null}
            </div>
            <Switch
              label={t('console.sip.field.self_signed')}
              hint={t('console.sip.field.self_signed.hint')}
              checked={form.allow_self_signed}
              onCheckedChange={(checked) => {
                patch({ allow_self_signed: checked });
              }}
            />
          </Section>
          <Section
            title={t('console.sip.section.nat')}
            description={t('console.sip.section.nat.desc')}
          >
            <Switch
              label={t('console.sip.field.rport')}
              hint={t('console.sip.field.rport.hint')}
              checked={form.rport}
              onCheckedChange={(checked) => {
                patch({ rport: checked });
              }}
            />
            <TextField
              id="sf-ka"
              className="num max-w-180"
              optional
              inputMode="numeric"
              label={t('console.sip.field.keepalive')}
              hint={t('console.sip.field.keepalive.hint')}
              value={form.keepalive}
              error={messages.keepalive}
              onChange={(event) => {
                patch({ keepalive: event.target.value });
              }}
            />
            <ChoiceField label={t('console.sip.field.nat')} hint={t('console.sip.field.nat.hint')}>
              <SegmentedControl
                name="sf-nat"
                label={t('console.sip.field.nat')}
                options={[
                  { value: 'none', label: t('console.sip.nat.none') },
                  { value: 'stun', label: t('console.sip.nat.stun') },
                ]}
                value={form.nat_mode}
                onValueChange={(value) => {
                  patch({ nat_mode: value });
                }}
              />
            </ChoiceField>
            {form.nat_mode === 'stun' ? (
              <TextField
                id="sf-stun"
                mono
                label={t('console.sip.field.stun_urls')}
                hint={t('console.sip.field.stun_urls.hint')}
                value={form.stun_urls}
                error={messages['nat.urls']}
                autoCapitalize="off"
                spellCheck={false}
                onChange={(event) => {
                  patch({ stun_urls: event.target.value });
                }}
              />
            ) : null}
          </Section>
          <Section
            title={t('console.sip.section.calls')}
            description={t('console.sip.section.calls.desc')}
          >
            <Select
              id="sf-dtmf"
              label={t('console.sip.field.dtmf')}
              hint={t('console.sip.field.dtmf.hint')}
              value={form.dtmf}
              onChange={(event) => {
                const chosen = parseChoice(event.target.value, DTMF_MODES);
                if (chosen !== undefined) {
                  patch({ dtmf: chosen });
                }
              }}
              options={[
                { value: 'rfc2833', label: t('console.sip.dtmf.rfc2833') },
                { value: 'info', label: t('console.sip.dtmf.info') },
                { value: 'inband', label: t('console.sip.dtmf.inband') },
              ]}
            />
            <TextField
              id="sf-vm"
              className="num max-w-180"
              optional
              label={t('console.sip.field.voicemail')}
              hint={t('console.sip.field.voicemail.hint')}
              value={form.voicemail_number}
              error={messages.voicemail_number}
              onChange={(event) => {
                patch({ voicemail_number: event.target.value });
              }}
            />
          </Section>
          <Section
            title={t('console.sip.section.credentials')}
            description={t('console.sip.section.credentials.desc')}
          >
            <CredentialModeChoice
              name="sf-credentials"
              legend={t('console.sip.credentials.default')}
              hint={t('console.sip.credentials.default_note')}
              value={form.credential_mode}
              onValueChange={(mode) => {
                patch({ credential_mode: mode });
              }}
            />
          </Section>
        </div>
        <div className="form-foot">
          {server === null ? null : (
            <span className="form-foot-note">
              {t('console.sip.form.used_by', { count: server.account_count })}
            </span>
          )}
          <LinkButton to="/sip-servers">{t('console.common.cancel')}</LinkButton>
          <Button type="submit" variant="primary" busy={save.busy}>
            {server === null ? t('console.sip.add') : t('console.common.save')}
          </Button>
        </div>
      </form>
      {server === null ? null : (
        <section className="card card-pad stack mt-5" aria-labelledby="sf-danger">
          <h2 id="sf-danger" className="section-title">
            {t('console.sip.delete.title')}
          </h2>
          <p className="hint">
            {server.account_count > 0
              ? t('console.sip.delete.blocked', { count: server.account_count })
              : t('console.sip.delete.body')}
          </p>
          <Button
            variant="danger"
            icon="trash"
            className="justify-self-start"
            disabled={server.account_count > 0}
            onClick={() => {
              setConfirmDelete(true);
            }}
          >
            {t('console.sip.delete.submit')}
          </Button>
        </section>
      )}
      {confirmDelete && server !== null ? (
        <Dialog
          role="alertdialog"
          danger
          title={t('console.sip.delete.confirm_title', { name: server.label })}
          onClose={() => {
            setConfirmDelete(false);
          }}
          footer={
            <>
              <Button
                onClick={() => {
                  setConfirmDelete(false);
                }}
                data-autofocus
              >
                {t('console.common.cancel')}
              </Button>
              <Button
                variant="danger"
                busy={remove.busy}
                onClick={() => {
                  void remove.run(server.id, server.etag).then((result) => {
                    if (result !== undefined) {
                      toast.show(t('console.sip.deleted'));
                      guard.allowNavigation();
                      void navigate('/sip-servers');
                    }
                  });
                }}
              >
                {t('console.sip.delete.submit')}
              </Button>
            </>
          }
        >
          <p>{t('console.sip.delete.body')}</p>
          {remove.error === null ? null : (
            <ErrorBanner
              error={remove.error}
              title={t('console.sip.delete.submit')}
              onReload={onReload}
            />
          )}
        </Dialog>
      ) : null}
      {guard.dialog}
    </>
  );
}

export function SipServerFormPage() {
  const { id } = useParams();
  const api = useApi();
  const existingId = id === undefined || id === 'new' ? null : id;
  const server = useResource(`sip-server|${existingId ?? 'new'}`, async () =>
    existingId === null ? null : api.getSipServer(existingId),
  );
  const title =
    existingId === null
      ? t('console.sip.add')
      : (server.data?.label ?? t('console.sip.form.loading'));
  usePageTitle(title);
  return (
    <>
      <Breadcrumb items={[{ label: t('console.nav.sip_servers'), to: '/sip-servers' }]} />
      <div className="page-head">
        <div>
          <h1>{title}</h1>
          <p>{t('console.sip.form.description')}</p>
        </div>
      </div>
      {existingId === null ? (
        <SipServerForm key="new" server={null} />
      ) : server.status === 'success' ? (
        <SipServerForm
          key={server.data?.etag ?? 'missing'}
          server={server.data}
          onReload={server.reload}
        />
      ) : server.status === 'error' ? (
        <ErrorState
          title={t('console.sip.error.title')}
          error={server.error}
          onRetry={server.reload}
        />
      ) : (
        <CardSkeleton label={t('console.sip.form.loading')} />
      )}
    </>
  );
}
