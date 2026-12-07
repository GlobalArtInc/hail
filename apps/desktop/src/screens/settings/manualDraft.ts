import type {
  EncryptionMode,
  PersonalAccountDetails,
  PersonalAccountDraft,
  TransportKind,
} from '../../backend/types';

export interface ManualFormValues {
  readonly label: string;
  readonly address: string;
  readonly displayName: string;
  readonly authUser: string;
  readonly port: string;
  readonly transport: TransportKind;
  readonly encryption: EncryptionMode;
  readonly password: string;
}

export type PasswordProblem = 'required' | 'server-changed';

export interface ManualProblems {
  readonly address: boolean;
  readonly port: boolean;
  readonly password: PasswordProblem | null;
}

export interface ManualCheck {
  readonly draft: PersonalAccountDraft | null;
  readonly problems: ManualProblems;
}

export const EMPTY_MANUAL_VALUES: ManualFormValues = {
  label: '',
  address: '',
  displayName: '',
  authUser: '',
  port: '',
  transport: 'tls',
  encryption: 'required',
  password: '',
};

const ADDRESS_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const PORT_PATTERN = /^[0-9]{1,5}$/;
const MAX_PORT = 65535;

export function valuesOf(label: string, details: PersonalAccountDetails): ManualFormValues {
  return {
    label,
    address: `${details.username}@${details.domain}`,
    displayName: details.displayName ?? '',
    authUser: details.authUser ?? '',
    port: details.port === null ? '' : String(details.port),
    transport: details.transport,
    encryption: details.encryption,
    password: '',
  };
}

function parsePort(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (trimmed === '') {
    return null;
  }
  if (!PORT_PATTERN.test(trimmed)) {
    return undefined;
  }
  const port = Number(trimmed);
  return port >= 1 && port <= MAX_PORT ? port : undefined;
}

function orNull(text: string): string | null {
  const trimmed = text.trim();
  return trimmed === '' ? null : trimmed;
}

export function checkManual(
  values: ManualFormValues,
  original: PersonalAccountDetails | null,
): ManualCheck {
  const address = values.address.trim();
  const addressOk = ADDRESS_PATTERN.test(address);
  const port = parsePort(values.port);
  const at = address.lastIndexOf('@');
  const username = addressOk ? address.slice(0, at) : '';
  const domain = addressOk ? address.slice(at + 1) : '';
  let password: PasswordProblem | null = null;
  if (values.password === '') {
    if (original === null) {
      password = 'required';
    } else if (
      addressOk &&
      port !== undefined &&
      (domain.toLowerCase() !== original.domain.toLowerCase() || port !== original.port)
    ) {
      password = 'server-changed';
    }
  }
  const problems: ManualProblems = {
    address: !addressOk,
    port: port === undefined,
    password,
  };
  if (!addressOk || port === undefined || password !== null) {
    return { draft: null, problems };
  }
  return {
    draft: {
      label: orNull(values.label),
      displayName: orNull(values.displayName),
      username,
      authUser: orNull(values.authUser),
      domain,
      port,
      transport: values.transport,
      encryption: values.encryption,
      password: values.password,
    },
    problems,
  };
}
