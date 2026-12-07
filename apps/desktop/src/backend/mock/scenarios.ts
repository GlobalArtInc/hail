import type { AppSnapshot, CallSignalling, DevScenario } from '../types';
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
  failed: (base) => withAccountStatus(base, SALES_LINE_ID, 'failed'),
  revoked: (base) => ({ ...base, revoked: true }),
  'no-accounts': (base) => ({ ...base, accounts: [] }),
  'personal-only': (base) => ({
    ...base,
    session: 'personal-only',
    user: null,
    accounts: [PERSONAL],
  }),
  'personal-denied': (base) => ({
    ...withAccountStatus(base, PERSONAL_ID, 'off-by-policy'),
    settings: { ...base.settings, personalAccountsAllowed: false },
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
  full: (base) => ({ ...base, contacts: CONTACTS, accounts: DEFAULT_ACCOUNTS }),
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
  { id: 'revoked', group: 'app' },
  { id: 'no-accounts', group: 'app' },
  { id: 'personal-only', group: 'app' },
  { id: 'personal-denied', group: 'app' },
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
