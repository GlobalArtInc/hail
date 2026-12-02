import type {
  AuthMethod,
  CreateSipAccountRequest,
  CredentialMode,
  FieldError,
  PasswordSettings,
  PolicySettings,
  SipAccountFields,
  SipServerFields,
} from '../api/contract';

const HOST_NAME =
  /^(?=.{1,253}$)[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$/i;
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const PIN = /^sha256:[A-Za-z0-9+/]{43}=$/;
const SIP_URI = /^sips?:[^\s/]+$/i;
const STUN_URL = /^stuns?:[^\s/,]+$/i;
const VOICEMAIL = /^[0-9*#]{1,32}$/;
const AOR_USER = /^[A-Za-z0-9._+-]{1,64}$/;
const VERSION_RANGE =
  /^\s*(?:(?:>=|<=|>|<|=)?\s*\d+(?:\.\d+){0,2})(?:\s*,\s*(?:>=|<=|>|<|=)?\s*\d+(?:\.\d+){0,2})*\s*$/;

export const DEFAULT_MIN_PASSWORD_LENGTH = 12;
export const CREDENTIAL_MODES: readonly CredentialMode[] = ['static', 'edge', 'ephemeral'];
export const AVAILABLE_CREDENTIAL_MODES: readonly CredentialMode[] = ['static'];
export const MIN_PASSWORD_LENGTH_FLOOR = 8;
export const MIN_PASSWORD_LENGTH_CEILING = 128;

function fieldError(field: string, code: FieldError['code']): FieldError {
  return { field, code };
}

function validateCredentialMode(value: CredentialMode): FieldError | null {
  return AVAILABLE_CREDENTIAL_MODES.includes(value)
    ? null
    : fieldError('credential_mode', 'invalid');
}

function isWholeNumber(value: number): boolean {
  return Number.isInteger(value);
}

export function validateEmail(value: string, field = 'email'): FieldError | null {
  if (value.trim() === '') {
    return fieldError(field, 'required');
  }
  return EMAIL.test(value.trim()) ? null : fieldError(field, 'invalid');
}

export function validateRequired(value: string, field: string): FieldError | null {
  return value.trim() === '' ? fieldError(field, 'required') : null;
}

export function validateHostName(value: string, field: string): FieldError | null {
  if (value.trim() === '') {
    return fieldError(field, 'required');
  }
  return HOST_NAME.test(value.trim()) ? null : fieldError(field, 'invalid');
}

export function validateOptionalHostName(value: string | null, field: string): FieldError | null {
  if (value === null || value.trim() === '') {
    return null;
  }
  return HOST_NAME.test(value.trim()) ? null : fieldError(field, 'invalid');
}

export function validatePort(value: number | null): FieldError | null {
  if (value === null) {
    return null;
  }
  return isWholeNumber(value) && value >= 1 && value <= 65535
    ? null
    : fieldError('port', 'out_of_range');
}

export function validateRange(
  value: number,
  field: string,
  min: number,
  max: number,
): FieldError | null {
  return isWholeNumber(value) && value >= min && value <= max
    ? null
    : fieldError(field, 'out_of_range');
}

export function validatePin(value: string, index: number): FieldError | null {
  return PIN.test(value) ? null : fieldError(`ca_pins.${String(index)}`, 'invalid');
}

export function validateSipServerFields(fields: SipServerFields): FieldError[] {
  const errors: (FieldError | null)[] = [
    validateRequired(fields.label, 'label'),
    validateHostName(fields.domain, 'domain'),
    validatePort(fields.port),
    validateOptionalHostName(fields.registrar, 'registrar'),
    fields.outbound_proxy !== null && fields.outbound_proxy.trim() !== ''
      ? SIP_URI.test(fields.outbound_proxy.trim())
        ? null
        : fieldError('outbound_proxy', 'invalid')
      : null,
    validateRange(fields.register_expires, 'register_expires', 60, 86400),
    fields.keepalive === null ? null : validateRange(fields.keepalive, 'keepalive', 5, 300),
    fields.voicemail_number !== null && fields.voicemail_number !== ''
      ? VOICEMAIL.test(fields.voicemail_number)
        ? null
        : fieldError('voicemail_number', 'invalid')
      : null,
    ...fields.ca_pins.map((pin, index) => validatePin(pin, index)),
    validateCredentialMode(fields.credential_mode),
  ];
  if (fields.nat.mode === 'stun') {
    if (fields.nat.urls.length === 0) {
      errors.push(fieldError('nat.urls', 'required'));
    } else if (fields.nat.urls.some((url) => !STUN_URL.test(url))) {
      errors.push(fieldError('nat.urls', 'invalid'));
    }
  }
  return errors.filter((error): error is FieldError => error !== null);
}

export function validateAccountFields(fields: SipAccountFields): FieldError[] {
  const errors: (FieldError | null)[] = [
    validateRequired(fields.sip_server_id, 'sip_server_id'),
    AOR_USER.test(fields.user)
      ? null
      : fieldError('user', fields.user === '' ? 'required' : 'invalid'),
    validateRequired(fields.auth_user, 'auth_user'),
    validateRequired(fields.display_name, 'display_name'),
    validateCredentialMode(fields.credential_mode),
  ];
  return errors.filter((error): error is FieldError => error !== null);
}

export function validateCreateAccount(request: CreateSipAccountRequest): FieldError[] {
  const errors = validateAccountFields(request);
  if (request.password === '') {
    errors.push(fieldError('password', 'required'));
  }
  return errors;
}

export function validatePasswordSettings(settings: PasswordSettings): FieldError[] {
  const errors = [
    validateRange(
      settings.min_length,
      'settings.min_length',
      MIN_PASSWORD_LENGTH_FLOOR,
      MIN_PASSWORD_LENGTH_CEILING,
    ),
    validateRange(settings.lockout_after, 'settings.lockout_after', 3, 100),
    validateRange(settings.lockout_minutes, 'settings.lockout_minutes', 1, 1440),
  ];
  return errors.filter((error): error is FieldError => error !== null);
}

export function validatePolicySettings(settings: PolicySettings): FieldError[] {
  const errors: (FieldError | null)[] = [
    settings.offline_grace_days === undefined
      ? null
      : validateRange(settings.offline_grace_days, 'offline_grace_days', 1, 365),
    settings.max_accounts === undefined
      ? null
      : validateRange(settings.max_accounts, 'max_accounts', 0, 100),
    settings.session_lifetime_days === undefined
      ? null
      : validateRange(settings.session_lifetime_days, 'session_lifetime_days', 1, 365),
    settings.allowed_versions === undefined || VERSION_RANGE.test(settings.allowed_versions)
      ? null
      : fieldError('allowed_versions', 'invalid'),
    settings['codecs.desktop.audio'] === undefined || settings['codecs.desktop.audio'].length <= 5
      ? null
      : fieldError('codecs.desktop.audio', 'too_long'),
  ];
  return errors.filter((error): error is FieldError => error !== null);
}

export function passwordMinLength(methods: readonly AuthMethod[]): number {
  const value = methods.find((method) => method.type === 'password')?.settings?.min_length;
  return value !== undefined &&
    Number.isInteger(value) &&
    value >= MIN_PASSWORD_LENGTH_FLOOR &&
    value <= MIN_PASSWORD_LENGTH_CEILING
    ? value
    : DEFAULT_MIN_PASSWORD_LENGTH;
}

export function validateNewPassword(
  value: string,
  minLength: number = DEFAULT_MIN_PASSWORD_LENGTH,
): FieldError | null {
  if (value === '') {
    return fieldError('password', 'required');
  }
  return value.length >= minLength ? null : fieldError('password', 'too_short');
}

export function errorFor(errors: readonly FieldError[], field: string): FieldError | undefined {
  return errors.find((error) => error.field === field);
}
