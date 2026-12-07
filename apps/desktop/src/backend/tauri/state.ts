import type {
  Account,
  AccountKind,
  AccountStatus,
  AppSnapshot,
  ChallengeFieldKind,
  PersonalAccountDetails,
  SessionKind,
  SignInState,
  SignInStep,
} from '../types';
import { DEFAULT_AUDIO_DEVICE } from '../types';
import type {
  WireAccount,
  WireAccountKind,
  WireAccountStatus,
  WireFieldKind,
  WireManualDetails,
  WireRole,
  WireServer,
  WireSessionKind,
  WireSignIn,
  WireSignInFailure,
  WireState,
} from './contract';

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
  registering: 'waiting-network',
  failed: 'failed',
  waiting_network: 'waiting-network',
  off_by_policy: 'off-by-policy',
};

const FAILURE_STEPS: Readonly<Record<WireSignInFailure, SignInStep>> = {
  not_found: 'notfound',
  tls: 'tls',
  offline: 'offline',
  needs_update: 'update',
  unavailable: 'offline',
  rejected: 'notfound',
};

const FIELD_KINDS: Readonly<Record<WireFieldKind, ChallengeFieldKind>> = {
  text: 'text',
  secret: 'secret',
  otp: 'code',
  choice: 'text',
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

function account(wire: WireAccount, server: WireServer | null): Account {
  const manual = wire.manual === null ? null : details(wire.manual);
  return {
    id: wire.id,
    label: wire.label,
    address: wire.address,
    authUser: wire.authUser,
    kind: ACCOUNT_KINDS[wire.kind],
    status: ACCOUNT_STATUSES[wire.status],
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

function signIn(wire: WireSignIn): SignInState {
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
            intro: wire.challenge.message,
            fields: wire.challenge.fields.map((field) => ({
              name: field.name,
              label: field.label,
              kind: FIELD_KINDS[field.kind],
            })),
          },
    serverMessage: wire.challenge?.error?.message ?? null,
    requiredVersion: wire.requiredVersion,
    provisioningDone: 0,
    acceptedAccounts: 0,
  };
}

function device(role: WireRole): string {
  return role.active ?? (role.choice === DEFAULT_AUDIO_DEVICE ? '' : role.choice);
}

export function applyWire(previous: AppSnapshot, wire: WireState): AppSnapshot {
  const server = wire.session.server;
  return {
    ...previous,
    core: wire.core,
    secretStore: wire.secretStore,
    session: SESSION_KINDS[wire.session.kind],
    revoked: wire.session.revoked,
    devMode: server?.devMode ?? false,
    server: wire.session.reachable ? 'reachable' : 'unreachable',
    accounts: wire.accounts.map((entry) => account(entry, server)),
    signIn: signIn(wire.signIn),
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
    diagnostics: { ...previous.diagnostics, traceEnabled: wire.diagnostics.trace.on },
    settings: {
      ...previous.settings,
      personalAccountsAllowed: wire.manualPolicy !== 'deny',
      doNotDisturb: wire.doNotDisturb,
    },
  };
}
