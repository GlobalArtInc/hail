import type { ChallengeForm, SignInMethod, SignInState, SignInStep } from '../types';
import { MOCK_ORGANISATION, MOCK_SERVER, MOCK_USER, SIGN_IN_START } from './fixtures';

export const SIGN_IN_STEPS: readonly SignInStep[] = [
  'address',
  'resolving',
  'notfound',
  'tls',
  'offline',
  'update',
  'methods',
  'challenge',
  'challenge-error',
  'locked',
  'change',
  'otp',
  'newer',
  'browser',
  'provisioning',
];

const HAIL_BROWSER: SignInMethod = { id: 'hail', label: 'Hail account', kind: 'browser' };

export const SIGN_IN_METHODS: readonly SignInMethod[] = [
  HAIL_BROWSER,
  { id: 'sso', label: 'Example SSO', kind: 'browser' },
  { id: 'windows', label: 'Windows sign-in', kind: 'unsupported' },
];

const SINGLE_METHOD: readonly SignInMethod[] = [HAIL_BROWSER];

const FORM_ONLY_METHOD: readonly SignInMethod[] = [
  { id: 'hail', label: 'Hail account', kind: 'challenge' },
];

export const PASSWORD_FORM: ChallengeForm = {
  stepId: 'credentials',
  intro: null,
  fields: [
    { name: 'username', label: 'Username', kind: 'text', required: true, options: null },
    { name: 'password', label: 'Password', kind: 'secret', required: true, options: null },
  ],
};

export const CHANGE_FORM: ChallengeForm = {
  stepId: 'change',
  intro: 'Your administrator set a temporary password. Choose a new one.',
  fields: [
    { name: 'new', label: 'New password', kind: 'secret', required: true, options: null },
    { name: 'repeat', label: 'Repeat new password', kind: 'secret', required: true, options: null },
  ],
};

export const OTP_FORM: ChallengeForm = {
  stepId: 'otp',
  intro: 'Enter the 6-digit code from your authenticator app.',
  fields: [{ name: 'code', label: 'One-time code', kind: 'code', required: true, options: null }],
};

const SERVER_ADDRESS = 'ana.ribeiro@example.com';
const ACCEPTED_ACCOUNTS = 2;
const PROVISIONING_STEPS = 3;

export const PROVISIONING_TARGET = PROVISIONING_STEPS;

export function domainOf(address: string): string {
  const trimmed = address.trim().toLowerCase();
  const at = trimmed.lastIndexOf('@');
  return at === -1 ? trimmed : trimmed.slice(at + 1);
}

export function resolveAddress(address: string, offline: boolean): SignInState {
  const domain = domainOf(address);
  const base: SignInState = { ...SIGN_IN_START, address, domain };
  if (offline) {
    return { ...base, step: 'offline' };
  }
  if (domain.includes('notfound')) {
    return { ...base, step: 'notfound' };
  }
  if (domain.includes('untrusted')) {
    return { ...base, step: 'tls', domain: MOCK_SERVER };
  }
  if (domain.includes('update')) {
    return {
      ...base,
      step: 'update',
      domain: MOCK_SERVER,
      organisation: MOCK_ORGANISATION,
      requiredVersion: '1.2.0',
    };
  }
  const found: SignInState = {
    ...base,
    domain: MOCK_SERVER,
    organisation: MOCK_ORGANISATION,
  };
  if (domain.includes('single')) {
    return startMethod({ ...found, methods: SINGLE_METHOD }, 'hail');
  }
  if (domain.includes('nobrowser')) {
    return startMethod({ ...found, methods: FORM_ONLY_METHOD }, 'hail');
  }
  return { ...found, step: 'methods', methods: SIGN_IN_METHODS };
}

export function startMethod(current: SignInState, methodId: string): SignInState {
  const method = current.methods.find((entry) => entry.id === methodId);
  if (method === undefined || method.kind === 'unsupported') {
    return current;
  }
  return method.kind === 'browser'
    ? { ...current, step: 'browser', serverMessage: null }
    : { ...current, step: 'challenge', challenge: PASSWORD_FORM, serverMessage: null };
}

export function afterChallenge(current: SignInState, password: string): SignInState {
  if (password === 'wrong') {
    return { ...current, step: 'challenge-error', serverMessage: 'Wrong username or password.' };
  }
  if (password === 'locked') {
    return {
      ...current,
      step: 'locked',
      serverMessage: 'Account locked after too many attempts. Ask your administrator.',
    };
  }
  if (password === 'change') {
    return { ...current, step: 'change', challenge: CHANGE_FORM, serverMessage: null };
  }
  if (password === 'otp') {
    return { ...current, step: 'otp', challenge: OTP_FORM, serverMessage: null };
  }
  if (password === 'newer') {
    return { ...current, step: 'newer', serverMessage: null };
  }
  return startProvisioning(current);
}

export function startProvisioning(current: SignInState): SignInState {
  return {
    ...current,
    step: 'provisioning',
    serverMessage: null,
    displayName: MOCK_USER.name,
    provisioningDone: 1,
    acceptedAccounts: 0,
  };
}

export function advanceProvisioning(current: SignInState): SignInState {
  const done = current.provisioningDone + 1;
  return { ...current, provisioningDone: done, acceptedAccounts: ACCEPTED_ACCOUNTS };
}

export function signInStateFor(step: SignInStep): SignInState {
  const known: SignInState = {
    ...SIGN_IN_START,
    address: SERVER_ADDRESS,
    domain: MOCK_SERVER,
    organisation: MOCK_ORGANISATION,
    methods: SIGN_IN_METHODS,
  };
  switch (step) {
    case 'address':
      return SIGN_IN_START;
    case 'resolving':
      return { ...SIGN_IN_START, step, address: SERVER_ADDRESS, domain: 'example.com' };
    case 'notfound':
      return { ...SIGN_IN_START, step, address: SERVER_ADDRESS, domain: 'example.com' };
    case 'offline':
      return { ...known, step, methods: [] };
    case 'tls':
      return { ...known, step, methods: [], organisation: null };
    case 'update':
      return { ...known, step, requiredVersion: '1.2.0', methods: [] };
    case 'methods':
    case 'newer':
    case 'browser':
      return { ...known, step };
    case 'challenge':
      return { ...known, step, challenge: PASSWORD_FORM };
    case 'challenge-error':
      return {
        ...known,
        step,
        challenge: PASSWORD_FORM,
        serverMessage: 'Wrong username or password.',
      };
    case 'locked':
      return {
        ...known,
        step,
        challenge: PASSWORD_FORM,
        serverMessage: 'Account locked after too many attempts. Ask your administrator.',
      };
    case 'change':
      return { ...known, step, challenge: CHANGE_FORM };
    case 'otp':
      return { ...known, step, challenge: OTP_FORM };
    case 'provisioning':
      return {
        ...known,
        step,
        displayName: MOCK_USER.name,
        provisioningDone: 2,
        acceptedAccounts: ACCEPTED_ACCOUNTS,
      };
  }
}
