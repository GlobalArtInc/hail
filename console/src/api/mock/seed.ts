import type {
  AuditEntry,
  Id,
  PolicyKey,
  PolicySettings,
  SipServerFields,
  Timestamp,
} from '../contract';
import type {
  AccountRecord,
  AssignmentRecord,
  DeviceRecord,
  GroupRecord,
  MockData,
  PolicyRecord,
  ServerRecord,
  UserRecord,
} from './records';

export const MOCK_NOW = '2026-12-02T10:36:00Z';
export const ADMIN_ID = 'usr_rui';
export const ORGANISATION_NAME = 'Example Corp';
export const SERVER_VERSION = '1.0.0';
export const SERVER_ADDRESS = 'hail.example.com';
export const PASSWORD_METHOD_ID = 'local';

const ORG_CREATED = '2026-11-12T10:15:00Z';

interface Revocation {
  at: Timestamp;
  by: Id;
}

interface UserSeed {
  id: Id;
  name: string;
  email: string;
  extension?: string;
  last: Timestamp | null;
  changed: Timestamp | null;
  status?: 'disabled';
  locked?: boolean;
  pending?: boolean;
  avatar?: string;
}

const USER_SEEDS: UserSeed[] = [
  {
    id: 'usr_ana',
    name: 'Ana Ribeiro',
    email: 'ana.ribeiro@example.com',
    extension: '2001',
    avatar: 'h00000000000000a1',
    last: '2026-12-02T09:41:00Z',
    changed: '2026-11-30T16:20:00Z',
  },
  {
    id: 'usr_marcus',
    name: 'Marcus Chen',
    email: 'marcus.chen@example.com',
    extension: '3001',
    last: '2026-12-02T08:12:00Z',
    changed: '2026-11-20T09:00:00Z',
  },
  {
    id: 'usr_priya',
    name: 'Priya Nair',
    email: 'priya.nair@example.com',
    extension: '2002',
    avatar: 'h00000000000000a2',
    last: '2026-12-01T17:55:00Z',
    changed: '2026-11-18T13:10:00Z',
  },
  {
    id: 'usr_tomas',
    name: 'Tomás Silva',
    email: 'tomas.silva@example.com',
    extension: '3002',
    last: null,
    changed: null,
    pending: true,
  },
  {
    id: 'usr_lena',
    name: 'Lena Novak',
    email: 'lena.novak@example.com',
    extension: '4001',
    last: '2026-11-28T14:20:00Z',
    changed: '2026-11-15T11:00:00Z',
    locked: true,
  },
  {
    id: 'usr_kwame',
    name: 'Kwame Mensah',
    email: 'kwame.mensah@example.com',
    extension: '3003',
    last: '2026-11-14T11:02:00Z',
    changed: '2026-11-13T10:00:00Z',
    status: 'disabled',
  },
  {
    id: 'usr_sofia',
    name: 'Sofia Lindqvist',
    email: 'sofia.lindqvist@example.com',
    extension: '5001',
    last: '2026-12-02T10:03:00Z',
    changed: '2026-11-22T08:45:00Z',
  },
  {
    id: 'usr_daniel',
    name: 'Daniel Okafor',
    email: 'daniel.okafor@example.com',
    last: null,
    changed: null,
  },
  {
    id: 'usr_hana',
    name: 'Hana Kobayashi',
    email: 'hana.kobayashi@example.com',
    extension: '2003',
    last: '2026-12-01T15:30:00Z',
    changed: '2026-11-25T12:00:00Z',
  },
  {
    id: 'usr_omar',
    name: 'Omar Haddad',
    email: 'omar.haddad@example.com',
    extension: '2004',
    last: '2026-11-30T09:05:00Z',
    changed: '2026-11-19T16:40:00Z',
  },
  {
    id: 'usr_rui',
    name: 'Rui Costa',
    email: 'rui.costa@example.com',
    last: '2026-12-02T10:20:00Z',
    changed: '2026-11-12T10:30:00Z',
  },
  {
    id: 'usr_elena',
    name: 'Elena Petrova',
    email: 'elena.petrova@example.com',
    extension: '2005',
    last: '2026-12-02T07:58:00Z',
    changed: '2026-11-24T14:15:00Z',
  },
];

function users(): UserRecord[] {
  return USER_SEEDS.map((seed) => ({
    id: seed.id,
    email: seed.email,
    display_name: seed.name,
    status: seed.status ?? 'active',
    locked_until: seed.locked === true ? '2026-12-02T10:45:00Z' : null,
    must_change_password: seed.pending === true,
    attributes: seed.extension === undefined ? {} : { extension: seed.extension },
    created_at: seed.id === ADMIN_ID ? ORG_CREATED : '2026-11-12T10:15:00Z',
    password_changed_at: seed.changed,
    failed_attempts: seed.locked === true ? 5 : 0,
    last_sign_in: seed.last,
    admin: seed.id === ADMIN_ID,
    version: 1,
    ...(seed.avatar === undefined ? {} : { avatar: seed.avatar }),
  }));
}

function groups(): GroupRecord[] {
  const make = (id: Id, name: string, members: Id[]): GroupRecord => ({
    id,
    name,
    source: 'local',
    member_ids: members,
    version: 1,
  });
  return [
    make('grp_sales', 'Sales', ['usr_ana', 'usr_priya', 'usr_hana', 'usr_omar', 'usr_elena']),
    make('grp_support', 'Support', ['usr_marcus', 'usr_tomas', 'usr_kwame']),
    make('grp_night', 'Night shift', ['usr_marcus', 'usr_elena']),
    make('grp_finance', 'Finance', ['usr_lena']),
    make('grp_management', 'Management', ['usr_sofia', 'usr_rui']),
  ];
}

function serverFields(
  partial: Partial<SipServerFields> & Pick<SipServerFields, 'label' | 'domain'>,
): SipServerFields {
  return {
    port: null,
    registrar: null,
    outbound_proxy: null,
    register: true,
    register_expires: 3600,
    transport: 'tls',
    srtp: 'required',
    allow_self_signed: false,
    ca_pins: [],
    rport: true,
    keepalive: 30,
    nat: { mode: 'none', urls: [] },
    dtmf: 'rfc2833',
    voicemail_number: null,
    credential_mode: 'static',
    ...partial,
  };
}

function servers(): ServerRecord[] {
  const make = (id: Id, fields: SipServerFields): ServerRecord => ({
    id,
    fields,
    created_at: '2026-11-12T11:00:00Z',
    updated_at: id === 'srv_main' ? '2026-12-02T10:12:04Z' : '2026-11-12T11:00:00Z',
    version: 1,
  });
  return [
    make(
      'srv_main',
      serverFields({
        label: 'Main PBX',
        domain: 'pbx.example.com',
        ca_pins: ['sha256:Q2hhbmdlIG1lIHRvIHlvdXIgb3duIFNQS0kgaGFzaCE='],
        nat: { mode: 'stun', urls: ['stun:stun.example.com:3478'] },
        voicemail_number: '*97',
      }),
    ),
    make(
      'srv_branch',
      serverFields({
        label: 'Branch office',
        domain: 'branch-pbx.example.com',
        port: 5061,
        srtp: 'optional',
        register_expires: 1800,
      }),
    ),
    make(
      'srv_lab',
      serverFields({
        label: 'Lab Asterisk',
        domain: 'lab.example.net',
        transport: 'udp',
        srtp: 'off',
        register_expires: 300,
        keepalive: 25,
      }),
    ),
  ];
}

interface AccountSeed {
  id: Id;
  server: Id;
  user: string;
  name: string;
  display?: string;
  passwordSet?: false;
}

const ACCOUNT_SEEDS: AccountSeed[] = [
  {
    id: 'acc_queue',
    server: 'srv_main',
    user: '2000',
    name: 'Sales queue',
    display: 'Example Corp Sales',
  },
  { id: 'acc_ana', server: 'srv_main', user: '2001', name: 'Sales line' },
  { id: 'acc_priya', server: 'srv_main', user: '2002', name: 'Priya Nair' },
  { id: 'acc_hana', server: 'srv_main', user: '2003', name: 'Hana Kobayashi' },
  { id: 'acc_support', server: 'srv_main', user: '3000', name: 'Support desk' },
  { id: 'acc_marcus', server: 'srv_main', user: '3001', name: 'Marcus Chen' },
  { id: 'acc_tomas', server: 'srv_main', user: '3002', name: 'Tomás Silva' },
  { id: 'acc_kwame', server: 'srv_main', user: '3003', name: 'Kwame Mensah' },
  { id: 'acc_lena', server: 'srv_main', user: '4001', name: 'Lena Novak' },
  { id: 'acc_sofia', server: 'srv_main', user: '5001', name: 'Sofia Lindqvist' },
  { id: 'acc_lisbon', server: 'srv_branch', user: '100', name: 'Lisbon reception' },
  { id: 'acc_branch_desk', server: 'srv_branch', user: '101', name: 'Branch desk' },
  { id: 'acc_branch_night', server: 'srv_branch', user: '102', name: 'Branch night line' },
  { id: 'acc_fax', server: 'srv_lab', user: '9001', name: 'Fax gateway test', passwordSet: false },
];

function accounts(): AccountRecord[] {
  return ACCOUNT_SEEDS.map((seed) => ({
    id: seed.id,
    fields: {
      sip_server_id: seed.server,
      user: seed.user,
      auth_user: seed.user,
      display_name: seed.name,
      call_display: seed.display ?? null,
      credential_mode: 'static',
    },
    password_set: seed.passwordSet !== false,
    password_changed_at: seed.passwordSet === false ? null : '2026-11-30T09:30:00Z',
    created_at: '2026-11-12T11:30:00Z',
    updated_at: '2026-11-30T09:30:00Z',
    version: 1,
  }));
}

function assignments(): AssignmentRecord[] {
  const rows: [Id, 'user' | 'group', Id, number][] = [
    ['acc_queue', 'group', 'grp_sales', 2],
    ['acc_queue', 'user', 'usr_sofia', 3],
    ['acc_ana', 'user', 'usr_ana', 1],
    ['acc_priya', 'user', 'usr_priya', 1],
    ['acc_hana', 'user', 'usr_hana', 1],
    ['acc_support', 'group', 'grp_support', 1],
    ['acc_support', 'group', 'grp_night', 1],
    ['acc_marcus', 'user', 'usr_marcus', 1],
    ['acc_tomas', 'user', 'usr_tomas', 1],
    ['acc_kwame', 'user', 'usr_kwame', 1],
    ['acc_lena', 'user', 'usr_lena', 1],
    ['acc_sofia', 'user', 'usr_sofia', 1],
    ['acc_branch_desk', 'group', 'grp_management', 1],
    ['acc_branch_night', 'group', 'grp_night', 2],
  ];
  return rows.map(([accountId, type, id, position], index) => ({
    id: `asg_${String(index + 1).padStart(2, '0')}`,
    account_id: accountId,
    assignee: { type, id },
    position,
    version: 1,
  }));
}

function devices(): DeviceRecord[] {
  const make = (
    id: Id,
    userId: Id,
    platform: string,
    os: string | null,
    model: string,
    app: string,
    last: Timestamp,
    revoked?: Revocation,
  ): DeviceRecord => ({
    id,
    user_id: userId,
    platform,
    os_version: os,
    model,
    app_version: app,
    core_version: app,
    revoked_at: revoked?.at ?? null,
    revoked_by: revoked?.by ?? null,
    last_seen: last,
    push_registered: false,
    version: 1,
  });
  return [
    make('dev_ana_mbp', 'usr_ana', 'macos', '15.2', 'MacBook Pro', '1.0.0', '2026-12-02T09:41:00Z'),
    make(
      'dev_ana_mini',
      'usr_ana',
      'macos',
      '14.7',
      'Mac mini (reception)',
      '1.0.0',
      '2026-11-29T18:03:00Z',
    ),
    make(
      'dev_marcus_air',
      'usr_marcus',
      'macos',
      '15.1',
      'MacBook Air',
      '1.0.0',
      '2026-12-02T08:12:00Z',
    ),
    make('dev_priya_imac', 'usr_priya', 'macos', '15.2', 'iMac', '1.0.0', '2026-12-01T17:55:00Z'),
    make(
      'dev_priya_cli',
      'usr_priya',
      'linux',
      null,
      'hail-cli on build-07',
      '1.0.0',
      '2026-12-01T03:00:00Z',
    ),
    make(
      'dev_kwame_mbp',
      'usr_kwame',
      'macos',
      '14.6',
      'MacBook Pro',
      '0.9.2',
      '2026-11-14T11:02:00Z',
      {
        at: '2026-11-14T11:30:00Z',
        by: ADMIN_ID,
      },
    ),
  ];
}

function policies(): Map<string, PolicyRecord> {
  const record = (settings: PolicySettings, locked: PolicyKey[]): PolicyRecord => ({
    settings,
    locked_keys: locked,
    version: 1,
  });
  return new Map<string, PolicyRecord>([
    [
      'org',
      record(
        {
          manual_accounts: 'allow',
          srtp_required: true,
          'codecs.desktop.audio': ['opus', 'g722', 'pcmu', 'pcma'],
          auto_update: 'auto',
          allowed_versions: '>=1.0.0, <2.0.0',
        },
        ['srtp_required', 'auto_update', 'allowed_versions'],
      ),
    ],
    [
      'group:grp_sales',
      record(
        { offline_grace_days: 14, 'codecs.desktop.audio': ['opus', 'g722', 'pcmu', 'pcma'] },
        [],
      ),
    ],
    ['group:grp_support', record({ manual_accounts: 'deny' }, [])],
    ['group:grp_management', record({ session_lifetime_days: 30 }, [])],
    ['user:usr_ana', record({ max_accounts: 3 }, [])],
  ]);
}

interface AuditTemplate {
  action: string;
  actor: 'user' | 'server' | 'unknown';
  result: 'ok' | 'fail';
}

const TEMPLATES: AuditTemplate[] = [
  { action: 'auth.sign_in', actor: 'user', result: 'ok' },
  { action: 'credentials.delivered', actor: 'user', result: 'ok' },
  { action: 'auth.sign_in', actor: 'user', result: 'ok' },
  { action: 'auth.sign_in_failed', actor: 'unknown', result: 'fail' },
  { action: 'sip_server.updated', actor: 'user', result: 'ok' },
  { action: 'user.disabled', actor: 'user', result: 'ok' },
  { action: 'device.revoked', actor: 'user', result: 'ok' },
  { action: 'policy.updated', actor: 'user', result: 'ok' },
  { action: 'user.enabled', actor: 'user', result: 'ok' },
  { action: 'auth.token_reuse', actor: 'user', result: 'fail' },
  { action: 'credentials.delivered', actor: 'user', result: 'ok' },
  { action: 'group.updated', actor: 'user', result: 'ok' },
];

const DIFFS: Record<string, AuditEntry['details']['diff']> = {
  'sip_server.updated': [
    { field: 'srtp', before: 'optional', after: 'required' },
    { field: 'ca_pins', before: [], after: ['sha256:Q2hh…ISE='] },
    { field: 'allow_self_signed', before: true, after: false },
  ],
  'policy.updated': [{ field: 'offline_grace_days', before: 7, after: 14 }],
  'group.updated': [{ field: 'name', before: 'Customer care', after: 'Support' }],
};

function audit(): AuditEntry[] {
  const nowMs = Date.parse(MOCK_NOW);
  const userSeeds = USER_SEEDS.filter((seed) => seed.status !== 'disabled');
  const deviceSeeds = devices();
  const accountNames = ACCOUNT_SEEDS.map((seed) => seed.name);
  const sources = ['198.51.100.17', '198.51.100.42', '203.0.113.24', '192.0.2.88', '192.0.2.201'];
  const entries: AuditEntry[] = [];
  const push = (entry: Omit<AuditEntry, 'id'>): void => {
    entries.push({ id: `aud_${String(entries.length + 1).padStart(3, '0')}`, ...entry });
  };
  const userActor = (userId: Id): AuditEntry['actor'] => {
    const seed = USER_SEEDS.find((item) => item.id === userId);
    return { type: 'user', id: userId, name: seed?.name ?? null };
  };
  const empty = { diff: [], params: {} };
  push({
    time: '2026-12-02T10:12:04Z',
    actor: userActor(ADMIN_ID),
    action: 'sip_server.updated',
    target: 'Main PBX',
    source_ip: '203.0.113.24',
    result: 'ok',
    request_id: '01JDZ5A9F1',
    details: { diff: DIFFS['sip_server.updated'] ?? [], params: {} },
  });
  push({
    time: '2026-12-02T09:41:37Z',
    actor: userActor('usr_ana'),
    action: 'credentials.delivered',
    target: 'Sales line · MacBook Pro',
    source_ip: '198.51.100.17',
    result: 'ok',
    request_id: '01JDZ4Z7C2',
    details: { diff: [], params: { account: 'Sales line' } },
  });
  push({
    time: '2026-12-02T09:41:35Z',
    actor: userActor('usr_ana'),
    action: 'auth.sign_in',
    target: 'MacBook Pro',
    source_ip: '198.51.100.17',
    result: 'ok',
    request_id: '01JDZ4Z7B8',
    details: { diff: [], params: { device: 'MacBook Pro' } },
  });
  push({
    time: '2026-12-02T10:30:12Z',
    actor: { type: 'unknown', id: null, name: null },
    action: 'auth.sign_in_failed',
    target: 'lena.novak@example.com',
    source_ip: '192.0.2.201',
    result: 'fail',
    request_id: '01JDZ53K10',
    details: empty,
  });
  push({
    time: '2026-12-02T10:29:50Z',
    actor: { type: 'unknown', id: null, name: null },
    action: 'auth.sign_in_failed',
    target: 'lena.novak@example.com',
    source_ip: '192.0.2.201',
    result: 'fail',
    request_id: '01JDZ52Q88',
    details: empty,
  });
  push({
    time: '2026-12-02T09:12:50Z',
    actor: { type: 'unknown', id: null, name: null },
    action: 'auth.sign_in_failed',
    target: 'admin',
    source_ip: '192.0.2.77',
    result: 'fail',
    request_id: '01JDZ4D3A5',
    details: empty,
  });
  push({
    time: '2026-12-02T08:00:00Z',
    actor: { type: 'server', id: null, name: null },
    action: 'dev_mode_enabled',
    target: null,
    source_ip: null,
    result: 'ok',
    request_id: null,
    details: { diff: [], params: { value: 'false' } },
  });
  push({
    time: '2026-12-02T08:00:00Z',
    actor: { type: 'server', id: null, name: null },
    action: 'server.started',
    target: `hail-server ${SERVER_VERSION}`,
    source_ip: null,
    result: 'ok',
    request_id: null,
    details: empty,
  });
  push({
    time: '2026-11-30T16:20:00Z',
    actor: userActor('usr_ana'),
    action: 'auth.password_changed',
    target: null,
    source_ip: '198.51.100.17',
    result: 'ok',
    request_id: '01JDV9C4T0',
    details: empty,
  });
  push({
    time: '2026-12-01T18:22:10Z',
    actor: userActor(ADMIN_ID),
    action: 'device.revoked',
    target: 'Kwame Mensah · MacBook Pro',
    source_ip: '203.0.113.24',
    result: 'ok',
    request_id: '01JDX8Q2M4',
    details: { diff: [], params: { device: 'MacBook Pro', user: 'Kwame Mensah' } },
  });
  push({
    time: '2026-12-01T18:21:55Z',
    actor: userActor(ADMIN_ID),
    action: 'user.disabled',
    target: 'Kwame Mensah',
    source_ip: '203.0.113.24',
    result: 'ok',
    request_id: '01JDX8Q1ZZ',
    details: { diff: [{ field: 'status', before: 'active', after: 'disabled' }], params: {} },
  });
  push({
    time: '2026-12-01T03:00:12Z',
    actor: userActor('usr_priya'),
    action: 'auth.token_reuse',
    target: 'hail-cli on build-07',
    source_ip: '192.0.2.88',
    result: 'fail',
    request_id: '01JDW1D5N7',
    details: empty,
  });

  let cursor = Date.parse('2026-12-01T03:00:12Z');
  let state = 7;
  const next = (modulus: number): number => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state % modulus;
  };
  while (entries.length < 200) {
    cursor -= (7 + next(55)) * 60000;
    if (cursor > nowMs) {
      continue;
    }
    const index = entries.length;
    const template = TEMPLATES[index % TEMPLATES.length];
    if (template === undefined) {
      continue;
    }
    const seed = userSeeds[next(userSeeds.length)];
    const device = deviceSeeds[next(deviceSeeds.length)];
    if (seed === undefined || device === undefined) {
      continue;
    }
    const accountName = accountNames[next(accountNames.length)] ?? 'Sales line';
    const deviceName = device.model ?? 'Device';
    const params: Record<string, string> = {};
    let target: string | null = null;
    if (template.action === 'auth.sign_in') {
      params.device = deviceName;
      target = deviceName;
    } else if (template.action === 'credentials.delivered') {
      params.account = accountName;
      target = `${accountName} · ${deviceName}`;
    } else if (template.action === 'auth.sign_in_failed') {
      target = seed.email;
    } else if (template.action === 'sip_server.updated') {
      target = ['Main PBX', 'Branch office', 'Lab Asterisk'][next(3)] ?? 'Main PBX';
    } else if (template.action === 'device.revoked') {
      params.device = deviceName;
      target = `${seed.name} · ${deviceName}`;
    } else if (template.action === 'policy.updated') {
      target = 'Organisation';
    } else if (template.action === 'group.updated') {
      target = 'Support';
    } else if (template.action === 'auth.token_reuse') {
      target = deviceName;
    } else {
      target = seed.name;
    }
    const admin =
      template.action.startsWith('user.') ||
      template.action.startsWith('sip_server.') ||
      template.action === 'policy.updated' ||
      template.action === 'device.revoked' ||
      template.action === 'group.updated';
    const actor: AuditEntry['actor'] =
      template.actor === 'unknown'
        ? { type: 'unknown', id: null, name: null }
        : userActor(admin ? ADMIN_ID : seed.id);
    const diff =
      DIFFS[template.action] ??
      (template.action === 'user.disabled'
        ? [{ field: 'status', before: 'active', after: 'disabled' }]
        : template.action === 'user.enabled'
          ? [{ field: 'status', before: 'disabled', after: 'active' }]
          : []);
    push({
      time: new Date(cursor).toISOString().replace('.000Z', 'Z'),
      actor,
      action: template.action,
      target,
      source_ip: sources[next(sources.length)] ?? null,
      result: template.result,
      request_id: `01JD${String(1000 + index)}${String(next(90) + 10)}`,
      details: { diff, params },
    });
  }
  return entries.sort((left, right) =>
    left.time < right.time ? 1 : left.time > right.time ? -1 : 0,
  );
}

export function seededData(): MockData {
  return {
    users: users(),
    groups: groups(),
    servers: servers(),
    accounts: accounts(),
    assignments: assignments(),
    methods: [
      {
        id: PASSWORD_METHOD_ID,
        label: 'Hail account',
        enabled: true,
        position: 1,
        settings: { min_length: 12, lockout_after: 5, lockout_minutes: 15 },
        version: 1,
      },
    ],
    devices: devices(),
    policies: policies(),
    audit: audit(),
    counter: 100,
    clock: Date.parse(MOCK_NOW),
  };
}

export function emptyData(): MockData {
  return {
    users: [],
    groups: [],
    servers: [],
    accounts: [],
    assignments: [],
    methods: [
      {
        id: PASSWORD_METHOD_ID,
        label: 'Hail account',
        enabled: false,
        position: 1,
        settings: { min_length: 12, lockout_after: 5, lockout_minutes: 15 },
        version: 1,
      },
    ],
    devices: [],
    policies: new Map<string, PolicyRecord>(),
    audit: [],
    counter: 100,
    clock: Date.parse(MOCK_NOW),
  };
}
