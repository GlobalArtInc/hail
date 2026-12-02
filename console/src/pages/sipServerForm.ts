import type {
  CredentialMode,
  Dtmf,
  FieldError,
  NatMode,
  SipServerFields,
  Srtp,
  Transport,
} from '../api/contract';
import { validateSipServerFields } from '../validation/rules';

export interface SipFormState {
  label: string;
  domain: string;
  port: string;
  registrar: string;
  outbound_proxy: string;
  register: boolean;
  register_expires: string;
  transport: Transport;
  srtp: Srtp;
  allow_self_signed: boolean;
  ca_pins: string[];
  rport: boolean;
  keepalive: string;
  nat_mode: NatMode;
  stun_urls: string;
  dtmf: Dtmf;
  credential_mode: CredentialMode;
  voicemail_number: string;
}

export function emptyForm(): SipFormState {
  return {
    label: '',
    domain: '',
    port: '',
    registrar: '',
    outbound_proxy: '',
    register: true,
    register_expires: '3600',
    transport: 'tls',
    srtp: 'required',
    allow_self_signed: false,
    ca_pins: [],
    rport: true,
    keepalive: '',
    nat_mode: 'none',
    stun_urls: '',
    dtmf: 'rfc2833',
    credential_mode: 'static',
    voicemail_number: '',
  };
}

export function toForm(fields: SipServerFields): SipFormState {
  return {
    label: fields.label,
    domain: fields.domain,
    port: fields.port === null ? '' : String(fields.port),
    registrar: fields.registrar ?? '',
    outbound_proxy: fields.outbound_proxy ?? '',
    register: fields.register,
    register_expires: String(fields.register_expires),
    transport: fields.transport,
    srtp: fields.srtp,
    allow_self_signed: fields.allow_self_signed,
    ca_pins: [...fields.ca_pins],
    rport: fields.rport,
    keepalive: fields.keepalive === null ? '' : String(fields.keepalive),
    nat_mode: fields.nat.mode,
    stun_urls: fields.nat.urls.join(', '),
    dtmf: fields.dtmf,
    credential_mode: fields.credential_mode,
    voicemail_number: fields.voicemail_number ?? '',
  };
}

function optionalText(value: string): string | null {
  const trimmed = value.trim();
  return trimmed === '' ? null : trimmed;
}

function wholeNumber(value: string): number {
  return value.trim() === '' ? Number.NaN : Number(value.trim());
}

export interface ParsedForm {
  fields: SipServerFields;
  errors: FieldError[];
}

export function parseForm(state: SipFormState): ParsedForm {
  const errors: FieldError[] = [];
  const port = state.port.trim() === '' ? null : wholeNumber(state.port);
  const keepalive = state.keepalive.trim() === '' ? null : wholeNumber(state.keepalive);
  const expires = wholeNumber(state.register_expires);
  const fields: SipServerFields = {
    label: state.label.trim(),
    domain: state.domain.trim(),
    port: port !== null && Number.isNaN(port) ? 0 : port,
    registrar: optionalText(state.registrar),
    outbound_proxy: optionalText(state.outbound_proxy),
    register: state.register,
    register_expires: Number.isNaN(expires) ? 0 : expires,
    transport: state.transport,
    srtp: state.srtp,
    allow_self_signed: state.allow_self_signed,
    ca_pins: state.ca_pins.map((pin) => pin.trim()),
    rport: state.rport,
    keepalive: keepalive !== null && Number.isNaN(keepalive) ? 0 : keepalive,
    nat: {
      mode: state.nat_mode,
      urls:
        state.nat_mode === 'stun'
          ? state.stun_urls
              .split(',')
              .map((url) => url.trim())
              .filter((url) => url !== '')
          : [],
    },
    dtmf: state.dtmf,
    voicemail_number: optionalText(state.voicemail_number),
    credential_mode: state.credential_mode,
  };
  errors.push(...validateSipServerFields(fields));
  return { fields, errors };
}
