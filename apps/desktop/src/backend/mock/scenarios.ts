import type {
  AppSnapshot,
  CallFailure,
  CallSignalling,
  DevScenario,
  RegistrationFailure,
} from '../types';
import {
  CONTACTS,
  DEFAULT_ACCOUNTS,
  HELENA,
  LAB_CALLER,
  LAB_LINE,
  LAB_LINE_ID,
  MARCUS,
  PERSONAL,
  PERSONAL_ID,
  PRIYA,
  SALES_LINE_ID,
  SALES_QUEUE_ID,
  SIGN_IN_START,
  UNKNOWN_CALLER,
  UPDATE,
  baseSnapshot,
  makeCall,
  makeIncoming,
} from './fixtures';
import { MOCK_AVATAR_OWN_ID, MOCK_AVATAR_TOKEN, withMockAvatarIds } from './avatar';
import { callLong, incomingLong, longText } from './longText';

export type ScenarioBuilder = (base: AppSnapshot) => AppSnapshot;

function withCalls(base: AppSnapshot, calls: AppSnapshot['calls']): AppSnapshot {
  return { ...base, calls, focusedCallId: calls[0]?.id ?? null };
}

function marcusTalking() {
  return makeCall('call-marcus', MARCUS, SALES_LINE_ID, { elapsedSeconds: 252 });
}

function outgoingSetup(signalling: CallSignalling) {
  return makeCall('call-marcus', MARCUS, SALES_LINE_ID, { phase: 'ringing', signalling });
}

function withFailure(
  base: AppSnapshot,
  failure: Omit<CallFailure, 'seq' | 'accountId'>,
): AppSnapshot {
  return { ...base, callFailure: { seq: 1, accountId: SALES_LINE_ID, ...failure } };
}

function withAccountStatus(
  base: AppSnapshot,
  accountId: string,
  status: AppSnapshot['accounts'][number]['status'],
): AppSnapshot {
  return {
    ...base,
    accounts: base.accounts.map((entry) => (entry.id === accountId ? { ...entry, status } : entry)),
  };
}

function withRegistrationFailure(
  base: AppSnapshot,
  registrationFailure: RegistrationFailure,
): AppSnapshot {
  return {
    ...base,
    accounts: base.accounts.map((entry) =>
      entry.id === SALES_LINE_ID ? { ...entry, status: 'failed', registrationFailure } : entry,
    ),
  };
}

const builders: Readonly<Record<string, ScenarioBuilder>> = {
  ready: (base) => base,
  offline: (base) => ({
    ...base,
    network: 'offline',
    accounts: base.accounts.map((entry) => ({ ...entry, status: 'waiting-network' })),
  }),
  unreachable: (base) => ({ ...base, server: 'unreachable' }),
  update: (base) => ({
    ...withAccountStatus(base, SALES_QUEUE_ID, 'needs-update'),
    update: { ...UPDATE, status: 'available', availableVersion: '1.2.0', requiredVersion: '1.2.0' },
  }),
  failed: (base) =>
    withRegistrationFailure(base, { reason: 'forbidden', status: 403, text: '403 Forbidden' }),
  'failed-limit': (base) =>
    withRegistrationFailure(base, {
      reason: 'limit',
      status: 403,
      text: '403 Maximum Registrations Exceeded',
    }),
  'failed-credentials': (base) =>
    withRegistrationFailure(base, {
      reason: 'credentials',
      status: 401,
      text: '401 Unauthorized',
    }),
  revoked: (base) => ({ ...base, revoked: true }),
  'no-accounts': (base) => ({ ...base, accounts: [] }),
  'personal-only': (base) => ({
    ...base,
    session: 'personal-only',
    user: null,
    accounts: [PERSONAL],
  }),
  'user-email-only': (base) => ({ ...base, user: base.user && { ...base.user, name: '' } }),
  'user-unknown': (base) => ({
    ...base,
    user: base.user && { ...base.user, name: '', email: '' },
  }),
  'personal-denied': (base) => ({
    ...withAccountStatus(base, PERSONAL_ID, 'off-by-policy'),
    settings: { ...base.settings, personalAccountsAllowed: false },
  }),
  'personal-view-only': (base) => ({
    ...base,
    settings: { ...base.settings, personalAccountsViewOnly: true },
  }),
  'first-run': (base) => ({
    ...base,
    session: 'needs-sign-in',
    user: null,
    accounts: [],
    signIn: SIGN_IN_START,
  }),
  call: (base) => withCalls(base, [marcusTalking()]),
  'call-calling': (base) => withCalls(base, [outgoingSetup('calling')]),
  'call-ringing': (base) => withCalls(base, [outgoingSetup('ringing')]),
  'call-early-media': (base) => withCalls(base, [outgoingSetup('early-media')]),
  'call-two': (base) =>
    withCalls(base, [
      marcusTalking(),
      makeCall('call-priya', PRIYA, SALES_LINE_ID, {
        phase: 'held',
        heldSeconds: 63,
        elapsedSeconds: 190,
      }),
    ]),
  'call-transfer-request': (base) =>
    withCalls(base, [
      {
        ...marcusTalking(),
        transferRequest: { id: 'transfer-1', target: 'sip:4410@pbx.example.com' },
      },
    ]),
  'call-insecure': (base) => ({
    ...withCalls(base, [
      makeCall('call-lab', LAB_CALLER, LAB_LINE_ID, {
        elapsedSeconds: 48,
        encrypted: false,
        quality: 'fair',
      }),
    ]),
    accounts: [...base.accounts, LAB_LINE],
  }),
  'call-reconnecting': (base) => withCalls(base, [{ ...marcusTalking(), reconnecting: true }]),
  'call-unrated': (base) => withCalls(base, [{ ...marcusTalking(), quality: null }]),
  'callfail-404': (base) =>
    withFailure(base, { number: 'sip:5551234@pbx.example.com', reason: 'rejected', status: 404 }),
  'callfail-484': (base) =>
    withFailure(base, { number: 'sip:55@pbx.example.com', reason: 'rejected', status: 484 }),
  'callfail-403': (base) =>
    withFailure(base, { number: 'sip:900123@pbx.example.com', reason: 'rejected', status: 403 }),
  'callfail-503': (base) =>
    withFailure(base, { number: 'sip:5551234@pbx.example.com', reason: 'rejected', status: 503 }),
  'callfail-busy': (base) =>
    withFailure(base, { number: 'sip:4410@pbx.example.com', reason: 'busy', status: 486 }),
  'callfail-no-answer': (base) =>
    withFailure(base, { number: 'sip:4410@pbx.example.com', reason: 'no-answer', status: null }),
  'callfail-network': (base) =>
    withFailure(base, { number: 'sip:4410@pbx.example.com', reason: 'network', status: null }),
  incoming: (base) => ({
    ...base,
    incoming: [makeIncoming('in-priya', PRIYA, SALES_LINE_ID)],
  }),
  'incoming-waiting': (base) => ({
    ...withCalls(base, [marcusTalking()]),
    incoming: [makeIncoming('in-helena', HELENA, SALES_QUEUE_ID)],
  }),
  'incoming-stacked': (base) => ({
    ...base,
    incoming: [
      makeIncoming('in-helena', HELENA, SALES_QUEUE_ID),
      makeIncoming('in-unknown', UNKNOWN_CALLER, SALES_LINE_ID),
    ],
  }),
  'diag-good': (base) => withCalls(base, [marcusTalking()]),
  'diag-poor': (base) => withCalls(base, [{ ...marcusTalking(), quality: 'poor' }]),
  'directory-ready': (base) => ({ ...base, directoryStatus: 'ready' }),
  'directory-loading': (base) => ({ ...base, directoryStatus: 'loading' }),
  'directory-error': (base) => ({ ...base, directoryStatus: 'error' }),
  'empty-history': (base) => ({ ...base, history: [], newMissedCount: 0 }),
  'empty-favourites': (base) => ({
    ...base,
    contacts: base.contacts.map((entry) => ({ ...entry, favourite: false })),
  }),
  full: (base) => ({
    ...base,
    contacts: withMockAvatarIds(CONTACTS),
    accounts: DEFAULT_ACCOUNTS,
    user: base.user && { ...base.user, id: MOCK_AVATAR_OWN_ID, avatar: MOCK_AVATAR_TOKEN },
  }),
  'long-text': longText,
  'call-long': callLong,
  'incoming-long': incomingLong,
  'about-current': (base) => ({ ...base, update: UPDATE }),
  'about-checking': (base) => ({ ...base, update: { ...UPDATE, status: 'checking' } }),
  'about-available': (base) => ({
    ...base,
    update: { ...UPDATE, status: 'available', availableVersion: '1.1.0' },
  }),
  'about-required': (base) => ({
    ...base,
    update: { ...UPDATE, status: 'required', requiredVersion: '1.2.0' },
  }),
  'audio-denied': (base) => ({
    ...base,
    audio: { ...base.audio, permission: 'denied', levelPercent: 0 },
  }),
  'audio-granted': (base) => ({
    ...base,
    audio: { ...base.audio, permission: 'granted', levelPercent: 40 },
  }),
};

export const SCENARIOS: readonly DevScenario[] = [
  { id: 'ready', group: 'app' },
  { id: 'offline', group: 'app' },
  { id: 'unreachable', group: 'app' },
  { id: 'update', group: 'app' },
  { id: 'failed', group: 'app' },
  { id: 'failed-limit', group: 'app' },
  { id: 'failed-credentials', group: 'app' },
  { id: 'revoked', group: 'app' },
  { id: 'no-accounts', group: 'app' },
  { id: 'personal-only', group: 'app' },
  { id: 'personal-denied', group: 'app' },
  { id: 'personal-view-only', group: 'app' },
  { id: 'user-email-only', group: 'app' },
  { id: 'user-unknown', group: 'app' },
  { id: 'first-run', group: 'app' },
  { id: 'call', group: 'call' },
  { id: 'call-calling', group: 'call' },
  { id: 'call-ringing', group: 'call' },
  { id: 'call-early-media', group: 'call' },
  { id: 'call-two', group: 'call' },
  { id: 'call-transfer-request', group: 'call' },
  { id: 'call-insecure', group: 'call' },
  { id: 'call-reconnecting', group: 'call' },
  { id: 'call-unrated', group: 'call' },
  { id: 'callfail-404', group: 'call' },
  { id: 'callfail-484', group: 'call' },
  { id: 'callfail-403', group: 'call' },
  { id: 'callfail-503', group: 'call' },
  { id: 'callfail-busy', group: 'call' },
  { id: 'callfail-no-answer', group: 'call' },
  { id: 'callfail-network', group: 'call' },
  { id: 'incoming', group: 'call' },
  { id: 'incoming-waiting', group: 'call' },
  { id: 'incoming-stacked', group: 'call' },
  { id: 'diag-good', group: 'diag' },
  { id: 'diag-poor', group: 'diag' },
  { id: 'directory-ready', group: 'data' },
  { id: 'directory-loading', group: 'data' },
  { id: 'directory-error', group: 'data' },
  { id: 'empty-history', group: 'data' },
  { id: 'empty-favourites', group: 'data' },
  { id: 'full', group: 'data' },
  { id: 'about-current', group: 'about' },
  { id: 'about-checking', group: 'about' },
  { id: 'about-available', group: 'about' },
  { id: 'about-required', group: 'about' },
  { id: 'audio-denied', group: 'about' },
  { id: 'audio-granted', group: 'about' },
];

export function hasScenario(id: string): boolean {
  return Object.hasOwn(builders, id);
}

export function buildScenario(id: string, devMode: boolean): AppSnapshot {
  const builder = builders[id];
  if (builder === undefined) {
    throw new Error(`Unknown scenario ${id}`);
  }
  return { ...builder({ ...baseSnapshot(), devMode }), devMode };
}
