import type {
  AssigneeKey,
  AuditEntry,
  FieldError,
  Group,
  GroupRef,
  Id,
  Page,
  PageQuery,
  Session,
  User,
  UserAccountEntry,
  UserRef,
} from '../contract';
import type { ApiError } from '../errors';
import { problem } from '../errors';
import type {
  AccountRecord,
  GroupRecord,
  MethodRecord,
  MockData,
  ServerRecord,
  UserRecord,
} from './records';
import {
  ADMIN_ID,
  ORGANISATION_NAME,
  PASSWORD_METHOD_ID,
  SERVER_ADDRESS,
  SERVER_VERSION,
} from './seed';

export const REQUEST_ID = '01JDZ4M2Q8';

export function etagOf(kind: string, id: Id, version: number): string {
  return `"${kind}-${id}-${String(version)}"`;
}

export function requireMatch(current: string, provided: string): void {
  if (provided === '') {
    throw problem(428, 'precondition_required', { request_id: REQUEST_ID });
  }
  if (provided !== current) {
    throw problem(412, 'precondition_failed', { request_id: REQUEST_ID });
  }
}

export function notFound(): ApiError {
  return problem(404, 'not_found', { request_id: REQUEST_ID });
}

export function invalid(errors: FieldError[]): ApiError {
  return problem(422, 'validation_failed', { errors, request_id: REQUEST_ID });
}

export function throwIfInvalid(errors: FieldError[]): void {
  if (errors.length > 0) {
    throw invalid(errors);
  }
}

function encodeCursor(offset: number): string {
  return btoa(`o:${String(offset)}`);
}

function decodeCursor(cursor: string | undefined): number {
  if (cursor === undefined || cursor === '') {
    return 0;
  }
  try {
    const decoded = atob(cursor);
    if (decoded.startsWith('o:')) {
      const offset = Number(decoded.slice(2));
      if (Number.isInteger(offset) && offset >= 0) {
        return offset;
      }
    }
  } catch {
    throw invalid([{ field: 'cursor', code: 'invalid' }]);
  }
  throw invalid([{ field: 'cursor', code: 'invalid' }]);
}

export function paginate<T>(
  items: T[],
  query: PageQuery,
  defaultLimit: number,
  withTotal: boolean,
): Page<T> {
  const limit = Math.min(Math.max(query.limit ?? defaultLimit, 1), 100);
  const offset = decodeCursor(query.cursor);
  const slice = items.slice(offset, offset + limit);
  return {
    items: slice,
    next_cursor: offset + limit < items.length ? encodeCursor(offset + limit) : null,
    total: withTotal ? items.length : null,
  };
}

export function matches(
  query: string | undefined,
  ...fields: (string | null | undefined)[]
): boolean {
  if (query === undefined || query.trim() === '') {
    return true;
  }
  const needle = query.trim().toLowerCase();
  return fields.some((field) => field?.toLowerCase().includes(needle) === true);
}

export function byteCompare(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

export function nextId(data: MockData, prefix: string): Id {
  data.counter += 1;
  return `${prefix}_${String(data.counter)}`;
}

export function tick(data: MockData): string {
  data.clock += 60000;
  return new Date(data.clock).toISOString().replace('.000Z', 'Z');
}

export function isLocked(user: UserRecord, data: MockData): boolean {
  return user.locked_until !== null && Date.parse(user.locked_until) > data.clock;
}

export function userGroups(data: MockData, userId: Id): GroupRecord[] {
  return data.groups
    .filter((group) => group.member_ids.includes(userId))
    .sort((left, right) => byteCompare(left.name, right.name) || byteCompare(left.id, right.id));
}

export function groupRef(group: GroupRecord): GroupRef {
  return { id: group.id, name: group.name };
}

export function userRef(user: UserRecord): UserRef {
  return { id: user.id, display_name: user.display_name, email: user.email };
}

export function findUser(data: MockData, id: Id): UserRecord {
  const user = data.users.find((item) => item.id === id);
  if (user === undefined) {
    throw notFound();
  }
  return user;
}

export function findGroup(data: MockData, id: Id): GroupRecord {
  const group = data.groups.find((item) => item.id === id);
  if (group === undefined) {
    throw notFound();
  }
  return group;
}

export function findServer(data: MockData, id: Id): ServerRecord {
  const server = data.servers.find((item) => item.id === id);
  if (server === undefined) {
    throw notFound();
  }
  return server;
}

export function findAccount(data: MockData, id: Id): AccountRecord {
  const account = data.accounts.find((item) => item.id === id);
  if (account === undefined) {
    throw notFound();
  }
  return account;
}

export function aorOf(data: MockData, account: AccountRecord): string {
  const server = data.servers.find((item) => item.id === account.fields.sip_server_id);
  return `sip:${account.fields.user}@${server?.fields.domain ?? ''}`;
}

export function accountEntries(data: MockData, userId: Id): UserAccountEntry[] {
  const groupIds = new Set(userGroups(data, userId).map((group) => group.id));
  const entries: UserAccountEntry[] = [];
  const sorted = [...data.assignments].sort(
    (left, right) => left.position - right.position || byteCompare(left.id, right.id),
  );
  for (const assignment of sorted) {
    const direct = assignment.assignee.type === 'user' && assignment.assignee.id === userId;
    const viaGroup = assignment.assignee.type === 'group' && groupIds.has(assignment.assignee.id);
    if (!direct && !viaGroup) {
      continue;
    }
    const existing = entries.findIndex((entry) => entry.account.id === assignment.account_id);
    if (existing !== -1 && !direct) {
      continue;
    }
    const account = data.accounts.find((item) => item.id === assignment.account_id);
    if (account === undefined) {
      continue;
    }
    const via =
      assignment.assignee.type === 'group'
        ? ({ type: 'group', group: groupRefById(data, assignment.assignee.id) } as const)
        : ({ type: 'user' } as const);
    const entry: UserAccountEntry = {
      assignment_id: assignment.id,
      position: assignment.position,
      account: {
        id: account.id,
        label: account.fields.display_name,
        aor: aorOf(data, account),
      },
      via,
    };
    if (existing === -1) {
      entries.push(entry);
    } else {
      entries[existing] = entry;
    }
  }
  return entries.sort((left, right) => left.position - right.position);
}

function groupRefById(data: MockData, id: Id): GroupRef {
  const group = data.groups.find((item) => item.id === id);
  return { id, name: group?.name ?? id };
}

export function activeDevices(data: MockData, userId: Id): number {
  return data.devices.filter((device) => device.user_id === userId && device.revoked_at === null)
    .length;
}

export function toUser(data: MockData, record: UserRecord): User {
  const user: User = {
    id: record.id,
    email: record.email,
    display_name: record.display_name,
    status: record.status,
    roles: record.admin ? ['admin'] : [],
    locked_until: isLocked(record, data) ? record.locked_until : null,
    must_change_password: record.must_change_password,
    groups: userGroups(data, record.id).map(groupRef),
    account_count: accountEntries(data, record.id).length,
    device_count: activeDevices(data, record.id),
    last_sign_in: record.last_sign_in,
    etag: etagOf('user', record.id, record.version),
    attributes: record.attributes,
    created_at: record.created_at,
    password_changed_at: record.password_changed_at,
    failed_attempts: record.failed_attempts,
  };
  if (record.avatar !== undefined) {
    user.avatar = record.avatar;
  }
  return user;
}

export const AVATAR_TYPES: readonly string[] = ['image/png', 'image/jpeg', 'image/webp'];
export const AVATAR_MAX_BYTES = 2 * 1024 * 1024;

export function avatarVersion(data: MockData): string {
  data.counter += 1;
  return `h${data.counter.toString(16).padStart(16, '0')}`;
}

const AVATAR_COLOURS: readonly string[] = [
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN4sCgGAAREAd/BJ6ImAAAAAElFTkSuQmCC',
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGOIWdADAALkAYmyCUyGAAAAAElFTkSuQmCC',
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGPoqTgBAANgAc1Dt8GjAAAAAElFTkSuQmCC',
];

export function avatarImage(id: string, version: string): string {
  let hash = 0;
  for (const char of `${id}${version}`) {
    hash = (hash * 31 + char.charCodeAt(0)) % AVATAR_COLOURS.length;
  }
  return `data:image/png;base64,${AVATAR_COLOURS[hash] ?? ''}`;
}

export function groupLines(data: MockData, group: GroupRecord): Group['lines'] {
  const accountIds = new Set(
    data.assignments
      .filter((item) => item.assignee.type === 'group' && item.assignee.id === group.id)
      .map((item) => item.account_id),
  );
  return data.accounts
    .filter((account) => accountIds.has(account.id))
    .map((account) => ({
      id: account.id,
      label: account.fields.display_name,
      aor: aorOf(data, account),
    }));
}

export function assigneeExists(data: MockData, key: AssigneeKey): boolean {
  return key.type === 'user'
    ? data.users.some((user) => user.id === key.id)
    : data.groups.some((group) => group.id === key.id);
}

export interface AuditInput {
  action: string;
  target: string | null;
  result?: AuditEntry['result'];
  params?: Record<string, string>;
  diff?: AuditEntry['details']['diff'];
}

export function record(data: MockData, input: AuditInput): void {
  const admin = data.users.find((user) => user.id === ADMIN_ID);
  const time = tick(data);
  data.audit.unshift({
    id: nextId(data, 'aud'),
    time,
    actor: { type: 'user', id: ADMIN_ID, name: admin?.display_name ?? 'Administrator' },
    action: input.action,
    target: input.target,
    source_ip: '203.0.113.24',
    result: input.result ?? 'ok',
    request_id: nextId(data, '01JDZ9'),
    details: { diff: input.diff ?? [], params: input.params ?? {} },
  });
}

export function buildSession(devMode: boolean): Session {
  return {
    admin: {
      id: ADMIN_ID,
      email: 'rui.costa@example.com',
      display_name: 'Rui Costa',
      roles: ['admin'],
    },
    csrf_token: 'mock-csrf-token',
    dev_mode: devMode,
    organisation_name: ORGANISATION_NAME,
    server: { version: SERVER_VERSION, address: SERVER_ADDRESS },
  };
}

const ALPHABET = 'abcdefghijkmnpqrstuvwxyz23456789';
const PASSWORD_GROUPS = 7;
const GROUP_LENGTH = 4;

export function generatePassword(): string {
  const bytes = new Uint8Array(PASSWORD_GROUPS * GROUP_LENGTH);
  crypto.getRandomValues(bytes);
  const chars = [...bytes].map((byte) => ALPHABET.charAt(byte % ALPHABET.length));
  return Array.from({ length: PASSWORD_GROUPS }, (_, group) =>
    chars.slice(group * GROUP_LENGTH, (group + 1) * GROUP_LENGTH).join(''),
  ).join('-');
}

export type DisableRefusal = 'cannot_disable_self' | 'last_admin';

export function disableRefusal(
  users: readonly UserRecord[],
  actorId: Id,
  targetId: Id,
): DisableRefusal | null {
  if (actorId === targetId) {
    return 'cannot_disable_self';
  }
  const target = users.find((user) => user.id === targetId);
  if (target?.admin !== true || target.status === 'disabled') {
    return null;
  }
  const others = users.filter(
    (user) => user.admin && user.status === 'active' && user.id !== targetId,
  );
  return others.length === 0 ? 'last_admin' : null;
}

export type RevokeRefusal = 'cannot_revoke_self' | 'last_admin';

export function revokeRefusal(
  users: readonly UserRecord[],
  actorId: Id,
  targetId: Id,
): RevokeRefusal | null {
  if (actorId === targetId) {
    return 'cannot_revoke_self';
  }
  return disableRefusal(users, actorId, targetId) === 'last_admin' ? 'last_admin' : null;
}

export type MethodRefusal = 'last_auth_method' | 'console_sign_in_method';

export function methodDisableRefusal(
  methods: readonly MethodRecord[],
  id: Id,
): MethodRefusal | null {
  const method = methods.find((item) => item.id === id);
  if (method === undefined || !method.enabled) {
    return null;
  }
  if (methods.filter((item) => item.enabled).length === 1) {
    return 'last_auth_method';
  }
  return id === PASSWORD_METHOD_ID ? 'console_sign_in_method' : null;
}
