import { partyFromContact } from '../party';
import { SIGN_IN_START, emptySnapshot } from '../snapshot';
import type {
  Account,
  AppSnapshot,
  AudioState,
  Call,
  Contact,
  DiagnosticsState,
  HistoryEntry,
  IncomingCall,
  Party,
  PersonalAccountDetails,
  UpdateState,
  UserProfile,
} from '../types';
import { DEFAULT_AUDIO_DEVICE } from '../types';

export const MOCK_NOW_MS = new Date(2026, 11, 2, 10, 14).getTime();
export const MOCK_SERVER = 'hail.example.com';
export const MOCK_ORGANISATION = 'Example Corp';
export { SIGN_IN_START };
export const MOCK_VERSION = '1.0.0';

const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;

export const MOCK_USER: UserProfile = {
  name: 'Ana Ribeiro',
  email: 'ana.ribeiro@example.com',
  server: MOCK_SERVER,
  organisation: MOCK_ORGANISATION,
  id: null,
  avatar: null,
};

export const SALES_LINE_ID = 'acc-sales-line';
export const SALES_QUEUE_ID = 'acc-sales-queue';
export const PERSONAL_ID = 'acc-personal';
export const LAB_LINE_ID = 'acc-lab-line';

function account(
  id: string,
  label: string,
  address: string,
  overrides: Partial<Account> = {},
): Account {
  return {
    id,
    label,
    address,
    authUser: null,
    kind: 'provisioned',
    status: 'registered',
    registrationFailure: null,
    serverLabel: 'Main PBX · pbx.example.com',
    transport: 'tls',
    encryption: 'required',
    registeredSinceMs: MOCK_NOW_MS - 33 * MINUTE_MS,
    ringEnabled: true,
    extension: null,
    proxy: null,
    manual: null,
    ...overrides,
  };
}

function personalDetails(username: string, domain: string): PersonalAccountDetails {
  return {
    displayName: null,
    username,
    authUser: null,
    domain,
    port: null,
    transport: 'tls',
    encryption: 'required',
  };
}

export const SALES_LINE = account(SALES_LINE_ID, 'Sales line', '2001@pbx.example.com', {
  authUser: '2001-auth',
  extension: '2001',
});
export const SALES_QUEUE = account(SALES_QUEUE_ID, 'Sales queue', '2000@pbx.example.com', {
  authUser: '2000-auth',
  extension: '2000',
});
export const PERSONAL = account(PERSONAL_ID, 'Personal', 'ana@sip.example.org', {
  kind: 'personal',
  serverLabel: 'sip.example.org',
  manual: personalDetails('ana', 'sip.example.org'),
});
export const LAB_LINE = account(LAB_LINE_ID, 'Lab line', 'lab@sip.example.org', {
  kind: 'personal',
  serverLabel: 'sip.example.org',
  manual: personalDetails('lab', 'sip.example.org'),
});

export const DEFAULT_ACCOUNTS: readonly Account[] = [SALES_LINE, SALES_QUEUE, PERSONAL];

function contact(id: string, name: string, overrides: Partial<Contact> = {}): Contact {
  return {
    id,
    name,
    extension: null,
    mobile: null,
    email: null,
    department: null,
    title: null,
    shared: false,
    personal: false,
    favourite: false,
    ...overrides,
  };
}

export const CONTACTS: readonly Contact[] = [
  contact('c-ana', 'Ana Ribeiro', { extension: '2001', department: 'Sales', title: 'Sales lead' }),
  contact('c-daniel', 'Daniel Okafor', { extension: '5120', department: 'Warehouse' }),
  contact('c-hana', 'Hana Kobayashi', { extension: '2014', department: 'Sales' }),
  contact('c-helena', 'Helena Weiss', {
    extension: '4410',
    department: 'Finance',
    favourite: true,
  }),
  contact('c-marcus', 'Marcus Chen', {
    extension: '3012',
    department: 'Support',
    favourite: true,
  }),
  contact('c-omar', 'Omar Haddad', {
    mobile: '+44 20 7946 0958',
    personal: true,
    favourite: true,
  }),
  contact('c-priya', 'Priya Nair', {
    extension: '2002',
    mobile: '+1 555 0139',
    email: 'priya.nair@example.com',
    department: 'Sales',
    title: 'Account manager',
    favourite: true,
  }),
  contact('c-priya-shah', 'Priya Shah', { extension: '5133', department: 'Warehouse' }),
  contact('c-queue', 'Sales queue', { extension: '2000', shared: true, favourite: true }),
  contact('c-sofia', 'Sofia Lindqvist', { extension: '1001', department: 'Management' }),
];

export function unknownParty(number: string): Party {
  return { name: null, number, extension: null };
}

function findContact(id: string): Contact {
  const found = CONTACTS.find((entry) => entry.id === id);
  if (found === undefined) {
    throw new Error(`Unknown fixture contact ${id}`);
  }
  return found;
}

export const MARCUS = partyFromContact(findContact('c-marcus'));
export const PRIYA = partyFromContact(findContact('c-priya'));
export const HELENA = partyFromContact(findContact('c-helena'));
export const UNKNOWN_CALLER = unknownParty('+1 555 0142');
export const LAB_CALLER = unknownParty('+1 555 0177');

function entry(
  id: string,
  direction: HistoryEntry['direction'],
  outcome: HistoryEntry['outcome'],
  party: Party,
  accountId: string,
  startedAtMs: number,
  durationSeconds: number,
): HistoryEntry {
  return { id, direction, outcome, party, accountId, startedAtMs, durationSeconds };
}

const TODAY = new Date(2026, 11, 2).getTime();

function at(dayStartMs: number, hours: number, minutes: number): number {
  return dayStartMs + (hours * 60 + minutes) * MINUTE_MS;
}

const YESTERDAY = TODAY - DAY_MS;

export const HISTORY: readonly HistoryEntry[] = [
  entry('h1', 'incoming', 'answered', MARCUS, SALES_LINE_ID, at(TODAY, 10, 2), 252),
  entry('h2', 'incoming', 'missed', UNKNOWN_CALLER, SALES_QUEUE_ID, at(TODAY, 9, 47), 0),
  entry('h3', 'outgoing', 'answered', PRIYA, SALES_LINE_ID, at(TODAY, 9, 30), 760),
  entry(
    'h4',
    'outgoing',
    'answered',
    { name: 'Voicemail', number: '*97', extension: null },
    SALES_LINE_ID,
    at(TODAY, 9, 5),
    48,
  ),
  entry(
    'h5',
    'incoming',
    'answered',
    { name: 'Omar Haddad', number: '+44 20 7946 0958', extension: null },
    PERSONAL_ID,
    at(YESTERDAY, 17, 20),
    125,
  ),
  entry(
    'h6',
    'outgoing',
    'no-answer',
    unknownParty('+1 555 0177'),
    SALES_LINE_ID,
    at(YESTERDAY, 16, 2),
    0,
  ),
  entry(
    'h7',
    'incoming',
    'missed',
    { name: 'Helena Weiss (2)', number: '4410', extension: '4410' },
    SALES_QUEUE_ID,
    at(YESTERDAY, 15, 44),
    0,
  ),
  entry(
    'h8',
    'incoming',
    'rejected',
    unknownParty('+1 555 0142'),
    SALES_LINE_ID,
    at(YESTERDAY, 11, 10),
    0,
  ),
];

export const AUDIO: AudioState = {
  available: true,
  inputs: [
    { id: 'in-macbook', name: 'MacBook Pro Microphone' },
    { id: 'in-evolve', name: 'Evolve 65 Headset' },
  ],
  outputs: [
    { id: 'out-evolve', name: 'Evolve 65 Headset' },
    { id: 'out-macbook', name: 'MacBook Pro Speakers' },
  ],
  inputId: 'in-macbook',
  outputId: 'out-evolve',
  ringerId: 'out-macbook',
  inputChoice: DEFAULT_AUDIO_DEVICE,
  outputChoice: 'out-evolve',
  ringerChoice: 'out-macbook',
  noiseReduction: true,
  autoGain: true,
  permission: 'granted',
  levelPercent: 40,
  test: 'idle',
};

export const UPDATE: UpdateState = {
  status: 'up-to-date',
  currentVersion: MOCK_VERSION,
  coreVersion: MOCK_VERSION,
  availableVersion: null,
  requiredVersion: null,
  managedBy: MOCK_ORGANISATION,
};

export const DIAGNOSTICS: DiagnosticsState = {
  call: null,
  registrations: [],
  localAddress: '192.0.2.24 · Wi-Fi',
  publicAddress: '203.0.113.50',
  lossSeries: [],
  jitterSeries: [],
  traceEnabled: false,
  reported: {},
  exportStatus: 'idle',
  lastExport: null,
};

export function makeCall(
  id: string,
  party: Party,
  accountId: string,
  overrides: Partial<Call> = {},
): Call {
  return {
    id,
    line: 0,
    party,
    accountId,
    direction: 'outgoing',
    phase: 'talking',
    signalling: null,
    holdPending: false,
    remoteHold: false,
    ending: false,
    transfer: { kind: 'none', stage: null },
    transferRequest: null,
    elapsedSeconds: 0,
    heldSeconds: 0,
    muted: false,
    encrypted: true,
    quality: 'good',
    reconnecting: false,
    dtmfSent: '',
    ...overrides,
  };
}

export function makeIncoming(id: string, party: Party, accountId: string): IncomingCall {
  return { id, party, accountId };
}

export function baseSnapshot(): AppSnapshot {
  return {
    ...emptySnapshot(),
    nowMs: MOCK_NOW_MS,
    core: { status: 'running', dataDirReady: true },
    session: 'signed-in',
    user: MOCK_USER,
    accounts: DEFAULT_ACCOUNTS,
    contacts: CONTACTS,
    history: HISTORY,
    newMissedCount: 2,
    voicemailCount: 3,
    audio: AUDIO,
    update: UPDATE,
    diagnostics: DIAGNOSTICS,
  };
}
