import type { Account, AppSnapshot, Contact, HistoryEntry, Party } from '../types';
import {
  MOCK_NOW_MS,
  PERSONAL,
  SALES_LINE,
  SALES_LINE_ID,
  SALES_QUEUE,
  makeCall,
  makeIncoming,
} from './fixtures';

const MINUTE_MS = 60_000;
const KOMPAAS = 'sip.kompaas.tech';

const SERBIAN: Party = {
  name: null,
  number: `sip:+381658108951@${KOMPAAS}`,
  extension: null,
};
const LONG_NAME: Party = {
  name: 'Aleksandrina Konstantinopoulou-Wellington',
  number: `sip:+381658108952@${KOMPAAS}`,
  extension: null,
};
const FOREIGN: Party = {
  name: null,
  number: 'sip:reception@pbx.other-company.example',
  extension: null,
};
const LONG_EXTENSION: Party = {
  name: 'Customer_Success_and_Onboarding_Desk_Amsterdam_Team',
  number: '4410',
  extension: '4410',
};

function account(source: Account, address: string): Account {
  return { ...source, address };
}

function entry(
  id: string,
  direction: HistoryEntry['direction'],
  outcome: HistoryEntry['outcome'],
  party: Party,
  minutesAgo: number,
): HistoryEntry {
  return {
    id,
    direction,
    outcome,
    party,
    accountId: SALES_LINE_ID,
    startedAtMs: MOCK_NOW_MS - minutesAgo * MINUTE_MS,
    durationSeconds: outcome === 'answered' ? 253 : 0,
  };
}

const HISTORY: readonly HistoryEntry[] = [
  entry('l1', 'incoming', 'answered', SERBIAN, 12),
  entry('l2', 'outgoing', 'answered', LONG_NAME, 40),
  entry('l3', 'incoming', 'missed', FOREIGN, 90),
  entry('l4', 'outgoing', 'no-answer', LONG_EXTENSION, 130),
  entry('l5', 'incoming', 'answered', { ...SERBIAN, number: '+381658108951' }, 26 * 60),
];

const CONTACTS: readonly Contact[] = [
  {
    id: 'lc-1',
    name: 'Aleksandrina Konstantinopoulou-Wellington',
    extension: '2001',
    mobile: '+381 65 810 8951',
    email: 'aleksandrina.konstantinopoulou-wellington@subsidiary.example.org',
    department: 'International Partnerships and Strategic Alliances',
    title: 'Director of Regional Operations for South-Eastern Europe',
    shared: true,
    personal: false,
    favourite: true,
  },
  {
    id: 'lc-2',
    name: 'Bo Li',
    extension: '2002',
    mobile: null,
    email: null,
    department: 'Sales',
    title: null,
    shared: false,
    personal: false,
    favourite: false,
  },
];

export function longText(base: AppSnapshot): AppSnapshot {
  return {
    ...base,
    accounts: [
      account(SALES_LINE, `2001@${KOMPAAS}`),
      account(SALES_QUEUE, `2000@${KOMPAAS}`),
      PERSONAL,
    ],
    contacts: CONTACTS,
    history: HISTORY,
    newMissedCount: 0,
    secretStore: { kind: 'ephemeral', backend: 'ephemeral', reason: 'missing_entitlement' },
  };
}

export function callLong(base: AppSnapshot): AppSnapshot {
  const prepared = longText(base);
  const calls = [
    makeCall('call-long-1', SERBIAN, SALES_LINE_ID, { elapsedSeconds: 252 }),
    makeCall('call-long-2', LONG_NAME, SALES_LINE_ID, {
      line: 1,
      phase: 'held',
      heldSeconds: 63,
      elapsedSeconds: 190,
    }),
  ];
  return { ...prepared, calls, focusedCallId: calls[0]?.id ?? null };
}

export function incomingLong(base: AppSnapshot): AppSnapshot {
  return {
    ...longText(base),
    incoming: [
      makeIncoming('in-long-1', SERBIAN, SALES_LINE_ID),
      makeIncoming('in-long-2', LONG_NAME, SALES_LINE_ID),
    ],
  };
}
