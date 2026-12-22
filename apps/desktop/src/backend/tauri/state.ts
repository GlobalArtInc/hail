import type {
  Account,
  AccountKind,
  AccountStatus,
  AppSnapshot,
  CallFailure,
  CallFailureReason,
  ChallengeFieldKind,
  SecretStoreBackend,
  SecretStoreKind,
  SecretStoreState,
  PersonalAccountDetails,
  RegistrationFailure,
  RegistrationFailureReason,
  SessionKind,
  SignInFailure,
  SignInState,
  SignInStep,
  UserProfile,
} from '../types';
import { DEFAULT_AUDIO_DEVICE } from '../types';
import type { WireCallFailure, WireCallFailureReason } from './callContract';
import type {
  WireAccount,
  WireAccountKind,
  WireAccountStatus,
  WireFieldKind,
  WireManualDetails,
  WireRegistrationFailure,
  WireRegistrationReason,
  WireRole,
  WireSecretStore,
  WireServer,
  WireSessionKind,
  WireSignIn,
  WireSignInFailure,
  WireState,
  WireUser,
} from './contract';
import { reportedStats } from './diagnostics';

const MS_PER_SECOND = 1000;

const SESSION_KINDS: Readonly<Record<WireSessionKind, SessionKind>> = {
  none: 'needs-sign-in',
  signed_in: 'signed-in',
  personal_only: 'personal-only',
};

const ACCOUNT_KINDS: Readonly<Record<WireAccountKind, AccountKind>> = {
  provisioned: 'provisioned',
  manual: 'personal',
};

const ACCOUNT_STATUSES: Readonly<Record<WireAccountStatus, AccountStatus>> = {
  registered: 'registered',
  registering: 'registering',
  failed: 'failed',
  waiting_network: 'waiting-network',
  off_by_policy: 'off-by-policy',
};

const REGISTRATION_REASONS: Readonly<Record<WireRegistrationReason, RegistrationFailureReason>> = {
  credentials: 'credentials',
  forbidden: 'forbidden',
  limit: 'limit',
  not_found: 'not-found',
  tls: 'tls',
  server: 'server',
  other: 'other',
};

const FAILURES: Readonly<Record<WireSignInFailure, SignInFailure>> = {
  not_found: 'not-found',
  tls: 'tls',
  offline: 'offline',
  needs_update: 'needs-update',
  unavailable: 'unavailable',
  rejected: 'rejected',
  timed_out: 'timed-out',
};

const FAILURE_STEPS: Readonly<Record<WireSignInFailure, SignInStep>> = {
  not_found: 'notfound',
  tls: 'tls',
  offline: 'offline',
  needs_update: 'update',
  unavailable: 'offline',
  rejected: 'address',
  timed_out: 'address',
};

const FIELD_KINDS: Readonly<Record<WireFieldKind, ChallengeFieldKind>> = {
  text: 'text',
  secret: 'secret',
  otp: 'code',
  choice: 'choice',
};

const FAILURE_REASONS: Readonly<Record<WireCallFailureReason, CallFailureReason>> = {
  rejected: 'rejected',
  busy: 'busy',
  no_answer: 'no-answer',
  failed: 'failed',
  network: 'network',
  other: 'other',
};

const SECRET_STORES: Readonly<Record<SecretStoreBackend, SecretStoreKind>> = {
  data_protection_keychain: 'system',
  secret_service: 'system',
  login_keychain: 'login-keychain',
  memory: 'ephemeral',
  ephemeral: 'ephemeral',
};

function details(wire: WireManualDetails): PersonalAccountDetails {
  return {
    displayName: wire.displayName,
    username: wire.username,
    authUser: wire.authUser,
    domain: wire.domain,
    port: wire.port,
    transport: wire.transport,
    encryption: wire.srtp,
  };
}

function registrationFailure(
  wire: WireRegistrationFailure | null | undefined,
): RegistrationFailure | null {
  if (wire === null || wire === undefined) {
    return null;
  }
  return { reason: REGISTRATION_REASONS[wire.reason], status: wire.status, text: wire.text };
}

function account(wire: WireAccount, server: WireServer | null): Account {
  const manual = wire.manual === null ? null : details(wire.manual);
  return {
    id: wire.id,
    label: wire.label,
    address: wire.address,
    authUser: wire.authUser,
    kind: ACCOUNT_KINDS[wire.kind],
    status: ACCOUNT_STATUSES[wire.status],
    registrationFailure:
      wire.status === 'failed' ? registrationFailure(wire.registrationFailure) : null,
    serverLabel: wire.manual?.domain ?? server?.domain ?? '',
    transport: manual?.transport ?? 'tls',
    encryption: manual?.encryption ?? 'required',
    registeredSinceMs: null,
    ringEnabled: true,
    extension: null,
    proxy: null,
    manual,
  };
}

function signInStep(wire: WireSignIn): SignInStep {
  switch (wire.step) {
    case 'failed':
      return FAILURE_STEPS[wire.failure ?? 'unavailable'];
    case 'challenge':
      return (wire.challenge?.error ?? null) === null ? 'challenge' : 'challenge-error';
    default:
      return wire.step;
  }
}

function signIn(wire: WireSignIn, receivedAtMs: number, accepted: number): SignInState {
  return {
    step: signInStep(wire),
    address: wire.address,
    domain: wire.domain,
    organisation: wire.organisation,
    displayName: null,
    methods: wire.methods,
    challenge:
      wire.challenge === null
        ? null
        : {
            stepId: wire.challenge.stepId,
            intro: wire.challenge.message,
            fields: wire.challenge.fields.map((field) => ({
              name: field.name,
              label: field.label,
              kind: FIELD_KINDS[field.kind],
              required: field.required,
              options: field.options,
            })),
          },
    serverMessage: wire.challenge?.error?.message ?? null,
    requiredVersion: wire.requiredVersion,
    provisioningDone: accepted > 0 ? 2 : 1,
    acceptedAccounts: accepted,
    failure: wire.failure === null ? null : FAILURES[wire.failure],
    busy: wire.busy,
    retryAtMs:
      wire.retryAfterSecs === null ? null : receivedAtMs + wire.retryAfterSecs * MS_PER_SECOND,
  };
}

function callFailure(wire: WireCallFailure | null): CallFailure | null {
  return wire === null
    ? null
    : {
        seq: wire.seq,
        number: wire.peer,
        accountId: wire.accountId,
        reason: FAILURE_REASONS[wire.reason],
        status: wire.status,
      };
}

function profile(server: WireServer, user: WireUser | null): UserProfile {
  return {
    name: user?.name ?? '',
    email: user?.email ?? '',
    id: user?.id ?? null,
    avatar: user?.avatar ?? null,
    server: server.domain,
    organisation: server.name,
  };
}

function secretStore(wire: WireSecretStore): SecretStoreState {
  return { kind: SECRET_STORES[wire.backend], backend: wire.backend, reason: wire.reason };
}

function device(role: WireRole): string {
  return role.active ?? (role.choice === DEFAULT_AUDIO_DEVICE ? '' : role.choice);
}

export function applyWire(previous: AppSnapshot, wire: WireState, signInAtMs: number): AppSnapshot {
  const server = wire.session.server;
  return {
    ...previous,
    core: wire.core,
    secretStore: secretStore(wire.secretStore),
    session: SESSION_KINDS[wire.session.kind],
    revoked: wire.session.revoked,
    devMode: server?.devMode ?? false,
    server: wire.session.reachable ? 'reachable' : 'unreachable',
    accounts: wire.accounts.map((entry) => account(entry, server)),
    callFailure: callFailure(wire.lastCallFailure),
    user: server === null ? null : profile(server, wire.user),
    signIn: signIn(
      wire.signIn,
      signInAtMs,
      wire.accounts.filter((entry) => entry.kind === 'provisioned').length,
    ),
    audio: {
      ...previous.audio,
      available: wire.audio.available,
      inputs: wire.audio.inputs,
      outputs: wire.audio.outputs,
      inputId: device(wire.audio.capture),
      outputId: device(wire.audio.playback),
      ringerId: device(wire.audio.ring),
      inputChoice: wire.audio.capture.choice,
      outputChoice: wire.audio.playback.choice,
      ringerChoice: wire.audio.ring.choice,
    },
    diagnostics: {
      ...previous.diagnostics,
      traceEnabled: wire.diagnostics.trace.on,
      reported: reportedStats(wire.diagnostics.stats),
    },
    settings: {
      ...previous.settings,
      personalAccountsAllowed: wire.manualPolicy !== 'deny',
      personalAccountsViewOnly: wire.manualPolicy === 'view_only',
      doNotDisturb: wire.doNotDisturb,
    },
  };
}
