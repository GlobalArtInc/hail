import type {
  AdminApi,
  IdempotencyKey,
  PasswordChangeRequest,
  SignInInfo,
  SignInMode,
  SignInRequest,
} from '../adminApi';
import type {
  Assignment,
  AttentionItem,
  AuditDiffRow,
  AuditEntry,
  AuditQuery,
  AuthMethod,
  AuthMethodOrderRequest,
  CreateAssignmentRequest,
  CreateGroupRequest,
  CreateSipAccountRequest,
  CreateUserRequest,
  CreateUserResponse,
  Device,
  DeviceListQuery,
  Etag,
  Group,
  GroupListQuery,
  GroupMemberQuery,
  GroupSummary,
  Id,
  JsonObject,
  JsonValue,
  ListResponse,
  Overview,
  Page,
  PageQuery,
  PolicyLayer,
  PolicyLayerInput,
  PolicyScope,
  PolicyTarget,
  ResetPasswordRequest,
  ResetPasswordResponse,
  Session,
  SipAccount,
  SipAccountListQuery,
  SipServer,
  SipServerFields,
  SipServerSummary,
  UpdateAssignmentRequest,
  UpdateAuthMethodRequest,
  UpdateGroupRequest,
  UpdateSipAccountRequest,
  UpdateUserRequest,
  User,
  UserAccountOrderRequest,
  UserDetail,
  UserListQuery,
  UserRef,
} from '../contract';
import { problem } from '../errors';
import {
  validateAccountFields,
  validateCreateAccount,
  validateEmail,
  passwordMinLength,
  validateNewPassword,
  validatePasswordSettings,
  validatePolicySettings,
  validateRequired,
  validateSipServerFields,
} from '../../validation/rules';
import {
  REQUEST_ID,
  accountEntries,
  aorOf,
  assigneeExists,
  buildSession,
  byteCompare,
  disableRefusal,
  methodDisableRefusal,
  revokeRefusal,
  etagOf,
  findAccount,
  findGroup,
  findServer,
  findUser,
  generatePassword,
  groupLines,
  invalid,
  isLocked,
  matches,
  nextId,
  notFound,
  paginate,
  record,
  requireMatch,
  throwIfInvalid,
  tick,
  toUser,
  AVATAR_MAX_BYTES,
  AVATAR_TYPES,
  avatarImage,
  avatarVersion,
  userGroups,
  userRef,
} from './engine';
import { cleanSettings, mergeLayers, POLICY_KEYS } from './policy';
import type { PolicyLayerEntry } from './policy';
import type {
  AccountRecord,
  AssignmentRecord,
  DeviceRecord,
  GroupRecord,
  MethodRecord,
  MockData,
  PolicyRecord,
  ServerRecord,
} from './records';
import {
  ADMIN_ID,
  ORGANISATION_NAME,
  SERVER_ADDRESS,
  SERVER_VERSION,
  emptyData,
  seededData,
} from './seed';

export type Scenario = 'default' | 'empty' | 'loading' | 'error' | 'save_error';

export interface MockOptions {
  latencyMs?: number;
  scenario?: () => Scenario;
  devMode?: () => boolean;
  storage?: Pick<Storage, 'getItem' | 'setItem'> | null;
}

interface Stored<T> {
  fingerprint: string;
  value: T;
}

interface ReplayStores {
  users: Map<IdempotencyKey, Stored<CreateUserResponse>>;
  groups: Map<IdempotencyKey, Stored<Group>>;
  servers: Map<IdempotencyKey, Stored<SipServer>>;
  accounts: Map<IdempotencyKey, Stored<SipAccount>>;
  assignments: Map<IdempotencyKey, Stored<Assignment>>;
}

function emptyReplays(): ReplayStores {
  return {
    users: new Map(),
    groups: new Map(),
    servers: new Map(),
    accounts: new Map(),
    assignments: new Map(),
  };
}

function once<T>(
  store: Map<IdempotencyKey, Stored<T>>,
  key: IdempotencyKey,
  request: unknown,
  create: () => T,
  keep: (value: T) => T = (value) => value,
): T {
  const fingerprint = JSON.stringify(request);
  const previous = store.get(key);
  if (previous !== undefined) {
    if (previous.fingerprint !== fingerprint) {
      throw problem(409, 'idempotency_conflict', { request_id: REQUEST_ID });
    }
    return structuredClone(previous.value);
  }
  const value = create();
  store.set(key, { fingerprint, value: structuredClone(keep(value)) });
  return value;
}

const SIGNED_OUT = 'signed-out';
const STORAGE_KEY = 'hail-console-mock-session';
const DAY_MS = 24 * 3600 * 1000;

function toJson(value: unknown): JsonValue {
  if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') {
    return value;
  }
  if (Array.isArray(value)) {
    return value.map(toJson);
  }
  if (typeof value === 'object' && value !== null) {
    const result: JsonObject = {};
    for (const [key, item] of Object.entries(value)) {
      result[key] = toJson(item);
    }
    return result;
  }
  return null;
}

function diffOf(before: object, after: object): AuditDiffRow[] {
  const previous = new Map<string, unknown>(Object.entries(before));
  const rows: AuditDiffRow[] = [];
  for (const [field, value] of Object.entries(after)) {
    const left = toJson(previous.get(field));
    const right = toJson(value);
    if (JSON.stringify(left) !== JSON.stringify(right)) {
      rows.push({ field, before: left, after: right });
    }
  }
  return rows;
}

export class MockAdminApi implements AdminApi {
  readonly signInMode: SignInMode = 'form';

  private readonly latencyMs: number;
  private readonly scenario: () => Scenario;
  private readonly devMode: () => boolean;
  private readonly storage: Pick<Storage, 'getItem' | 'setItem'> | null;
  private seeded: MockData;
  private blank: MockData;
  private replays: ReplayStores = emptyReplays();
  private signedIn = true;

  constructor(options: MockOptions = {}) {
    this.latencyMs = options.latencyMs ?? 250;
    this.scenario = options.scenario ?? ((): Scenario => 'default');
    this.devMode = options.devMode ?? ((): boolean => false);
    this.storage = options.storage ?? null;
    this.seeded = seededData();
    this.blank = emptyData();
    this.signedIn = this.storage?.getItem(STORAGE_KEY) !== SIGNED_OUT;
  }

  reset(): void {
    this.seeded = seededData();
    this.blank = emptyData();
    this.replays = emptyReplays();
  }

  private minLength(data: MockData): number {
    return passwordMinLength(this.methodList(data).items);
  }

  private current(): MockData {
    return this.scenario() === 'empty' ? this.blank : this.seeded;
  }

  private async pause(): Promise<void> {
    if (this.latencyMs > 0) {
      await new Promise<void>((resolve) => {
        setTimeout(resolve, this.latencyMs);
      });
    }
  }

  private requireSession(): void {
    if (!this.signedIn) {
      throw problem(401, 'unauthenticated', {
        request_id: REQUEST_ID,
        sign_in_url: '/oauth/authorize?client_id=hail-console',
      });
    }
  }

  private async read<T>(action: (data: MockData) => T): Promise<T> {
    await this.pause();
    this.requireSession();
    const scenario = this.scenario();
    if (scenario === 'loading') {
      return new Promise<T>(() => undefined);
    }
    if (scenario === 'error') {
      throw problem(503, 'service_unavailable', { request_id: REQUEST_ID });
    }
    return action(this.current());
  }

  private async write<T>(action: (data: MockData) => T): Promise<T> {
    await this.pause();
    this.requireSession();
    const scenario = this.scenario();
    if (scenario === 'error') {
      throw problem(503, 'service_unavailable', { request_id: REQUEST_ID });
    }
    if (scenario === 'save_error') {
      throw problem(409, 'conflict', { request_id: REQUEST_ID });
    }
    return action(this.current());
  }

  async getSignInInfo(): Promise<SignInInfo> {
    await this.pause();
    return {
      organisation_name: ORGANISATION_NAME,
      dev_mode: this.devMode(),
      server_address: SERVER_ADDRESS,
      server_version: SERVER_VERSION,
    };
  }

  async getSession(): Promise<Session> {
    await this.pause();
    this.requireSession();
    return buildSession(this.devMode());
  }

  async signIn(request: SignInRequest): Promise<Session> {
    await this.pause();
    const username = request.username.trim().toLowerCase();
    if (username.includes('unavailable')) {
      throw problem(503, 'service_unavailable', {
        request_id: REQUEST_ID,
        retry_after_seconds: 60,
      });
    }
    if (username.includes('locked')) {
      throw problem(429, 'rate_limited', { request_id: REQUEST_ID, retry_after_seconds: 900 });
    }
    if (request.password === '' || request.password === 'wrong') {
      throw problem(401, 'invalid_credentials', { request_id: REQUEST_ID });
    }
    if (username.includes('change')) {
      throw problem(403, 'password_change_required', { request_id: REQUEST_ID });
    }
    this.signedIn = true;
    this.storage?.setItem(STORAGE_KEY, 'signed-in');
    return buildSession(this.devMode());
  }

  async changeInitialPassword(request: PasswordChangeRequest): Promise<Session> {
    await this.pause();
    const error = validateNewPassword(request.new_password, this.minLength(this.current()));
    if (error !== null) {
      throw invalid([{ ...error, field: 'new_password' }]);
    }
    if (request.new_password === request.password) {
      throw invalid([{ field: 'new_password', code: 'invalid' }]);
    }
    this.signedIn = true;
    this.storage?.setItem(STORAGE_KEY, 'signed-in');
    return buildSession(this.devMode());
  }

  async redirectToSignIn(): Promise<Session | null> {
    await this.pause();
    return this.signedIn ? buildSession(this.devMode()) : null;
  }

  async signOut(): Promise<void> {
    await this.pause();
    this.signedIn = false;
    this.storage?.setItem(STORAGE_KEY, SIGNED_OUT);
  }

  getOverview(): Promise<Overview> {
    return this.read((data) => {
      const activeUsers = data.users.filter((user) => user.status === 'active');
      const lockedUsers = activeUsers.filter((user) => isLocked(user, data));
      const assigned = new Set(data.assignments.map((item) => item.account_id));
      const unassigned = data.accounts.filter((account) => !assigned.has(account.id));
      const since = data.clock - DAY_MS;
      const failed = data.audit.filter(
        (entry) => entry.action === 'auth.sign_in_failed' && Date.parse(entry.time) >= since,
      );
      const attention: AttentionItem[] = [];
      if (unassigned.length > 0) {
        attention.push({
          kind: 'unassigned_accounts',
          severity: 'warning',
          params: {
            count: unassigned.length,
            names: unassigned
              .slice(0, 2)
              .map((account) => account.fields.display_name)
              .join(' and '),
          },
          link: { entity: 'accounts', id: null },
        });
      }
      for (const server of data.servers) {
        if (server.fields.srtp === 'off' && server.fields.transport !== 'tls') {
          attention.push({
            kind: 'unencrypted_server',
            severity: 'warning',
            params: {
              server: server.fields.label,
              transport: server.fields.transport.toUpperCase(),
            },
            link: { entity: 'sip_server', id: server.id },
          });
        }
      }
      for (const user of lockedUsers) {
        const lastFailure = failed.find((entry) => entry.target === user.email);
        attention.push({
          kind: 'locked_user',
          severity: 'danger',
          params: {
            name: user.display_name,
            count: user.failed_attempts,
            at: lastFailure?.time ?? data.audit[0]?.time ?? '',
            until: user.locked_until ?? '',
          },
          link: { entity: 'user', id: user.id },
        });
      }
      for (const user of activeUsers) {
        if (user.must_change_password && user.last_sign_in === null) {
          attention.push({
            kind: 'pending_user',
            severity: 'warning',
            params: { name: user.display_name },
            link: { entity: 'user', id: user.id },
          });
        }
      }
      const devices = data.devices.filter((device) => device.revoked_at === null);
      return {
        users: {
          total: data.users.length,
          disabled: data.users.filter((user) => user.status === 'disabled').length,
          locked: lockedUsers.length,
        },
        devices: {
          active: devices.length,
          seen_today: devices.filter((device) => Date.parse(device.last_seen) >= since).length,
        },
        accounts: { total: data.accounts.length, unassigned: unassigned.length },
        failed_sign_ins: {
          count: failed.length,
          addresses: new Set(failed.map((entry) => entry.source_ip)).size,
        },
        attention,
        recent_activity: this.visibleAudit(data).slice(0, 5),
        setup: {
          admin_created: true,
          sip_server: data.servers.length > 0,
          account: data.accounts.length > 0,
          users: data.users.length > 0,
          assignment: data.assignments.length > 0,
          app_signed_in: data.devices.length > 0,
        },
        server: { version: SERVER_VERSION, address: SERVER_ADDRESS, dev_mode: this.devMode() },
        enabled_methods: data.methods
          .filter((method) => method.enabled)
          .map((method) => method.label),
      };
    });
  }

  listUsers(query: UserListQuery): Promise<Page<User>> {
    return this.read((data) => {
      const rows = data.users
        .filter((user) => matches(query.q, user.display_name, user.email))
        .filter((user) => {
          const locked = isLocked(user, data);
          if (query.status === 'active') {
            return user.status === 'active' && !locked;
          }
          if (query.status === 'disabled') {
            return user.status === 'disabled';
          }
          if (query.status === 'locked') {
            return user.status === 'active' && locked;
          }
          return true;
        })
        .filter((user) => {
          if (query.group_id === undefined || query.group_id === '') {
            return true;
          }
          return userGroups(data, user.id).some((group) => group.id === query.group_id);
        })
        .sort((left, right) => left.display_name.localeCompare(right.display_name, 'en'));
      const page = paginate(rows, query, 25, true);
      return { ...page, items: page.items.map((user) => toUser(data, user)) };
    });
  }

  createUser(request: CreateUserRequest, key: IdempotencyKey): Promise<CreateUserResponse> {
    return this.write((data) =>
      once(
        this.replays.users,
        key,
        request,
        () => this.insertUser(data, request),
        (response) => ({
          ...response,
          one_time_password: null,
          password_unavailable: response.one_time_password !== null,
        }),
      ),
    );
  }

  private insertUser(data: MockData, request: CreateUserRequest): CreateUserResponse {
    const errors = [
      validateRequired(request.display_name, 'display_name'),
      validateEmail(request.email),
      request.password.mode === 'set'
        ? validateNewPassword(request.password.value, this.minLength(data))
        : null,
    ].filter((error) => error !== null);
    throwIfInvalid(errors);
    const email = request.email.trim();
    if (data.users.some((user) => user.email.toLowerCase() === email.toLowerCase())) {
      throw problem(409, 'email_taken', {
        request_id: REQUEST_ID,
        errors: [{ field: 'email', code: 'taken' }],
      });
    }
    const groups = request.group_ids.map((id) => findGroup(data, id));
    const created = tick(data);
    const id = nextId(data, 'usr');
    data.users.push({
      id,
      email,
      display_name: request.display_name.trim(),
      status: 'active',
      locked_until: null,
      must_change_password: true,
      attributes: request.attributes ?? {},
      created_at: created,
      password_changed_at: created,
      failed_attempts: 0,
      last_sign_in: null,
      admin: false,
      version: 1,
    });
    for (const group of groups) {
      group.member_ids.push(id);
    }
    record(data, {
      action: 'user.created',
      target: request.display_name.trim(),
      diff: [],
    });
    const user = toUser(data, findUser(data, id));
    return {
      user,
      one_time_password: request.password.mode === 'generate' ? generatePassword() : null,
      password_unavailable: false,
    };
  }

  getUser(id: Id): Promise<UserDetail> {
    return this.read((data) => this.userDetail(data, id));
  }

  private userDetail(data: MockData, id: Id): UserDetail {
    const user = findUser(data, id);
    return {
      ...toUser(data, user),
      accounts: accountEntries(data, id),
      devices: data.devices
        .filter((device) => device.user_id === id)
        .sort((left, right) => (left.last_seen < right.last_seen ? 1 : -1))
        .map((device) => this.toDevice(data, device)),
      activity: this.visibleAudit(data)
        .filter((entry) => entry.actor.id === id)
        .slice(0, 3),
    };
  }

  updateUser(id: Id, request: UpdateUserRequest, etag: Etag): Promise<User> {
    return this.write((data) => {
      const user = findUser(data, id);
      requireMatch(etagOf('user', user.id, user.version), etag);
      const errors = [
        request.display_name === undefined
          ? null
          : validateRequired(request.display_name, 'display_name'),
        request.email === undefined ? null : validateEmail(request.email),
      ].filter((error) => error !== null);
      throwIfInvalid(errors);
      if (
        request.email !== undefined &&
        data.users.some(
          (other) =>
            other.id !== id &&
            other.email.toLowerCase() === (request.email ?? '').trim().toLowerCase(),
        )
      ) {
        throw problem(409, 'email_taken', {
          request_id: REQUEST_ID,
          errors: [{ field: 'email', code: 'taken' }],
        });
      }
      const before = {
        display_name: user.display_name,
        email: user.email,
        extension: user.attributes.extension ?? null,
        must_change_password: user.must_change_password,
      };
      if (request.display_name !== undefined) {
        user.display_name = request.display_name.trim();
      }
      if (request.email !== undefined) {
        user.email = request.email.trim();
      }
      if (request.attributes !== undefined) {
        user.attributes = request.attributes;
      }
      if (request.must_change_password !== undefined) {
        user.must_change_password = request.must_change_password;
      }
      user.version += 1;
      record(data, {
        action: 'user.updated',
        target: user.display_name,
        diff: diffOf(before, {
          display_name: user.display_name,
          email: user.email,
          extension: user.attributes.extension ?? null,
          must_change_password: user.must_change_password,
        }),
      });
      return toUser(data, user);
    });
  }

  disableUser(id: Id): Promise<User> {
    return this.write((data) => {
      const user = findUser(data, id);
      const refusal = disableRefusal(data.users, ADMIN_ID, id);
      if (refusal !== null) {
        throw problem(409, refusal, { request_id: REQUEST_ID });
      }
      if (user.status !== 'disabled') {
        user.status = 'disabled';
        user.version += 1;
        const at = tick(data);
        for (const device of data.devices) {
          if (device.user_id === id && device.revoked_at === null) {
            device.revoked_at = at;
            device.revoked_by = ADMIN_ID;
            device.version += 1;
          }
        }
        record(data, {
          action: 'user.disabled',
          target: user.display_name,
          diff: [{ field: 'status', before: 'active', after: 'disabled' }],
        });
      }
      return toUser(data, user);
    });
  }

  enableUser(id: Id): Promise<User> {
    return this.write((data) => {
      const user = findUser(data, id);
      if (user.status !== 'active') {
        user.status = 'active';
        user.version += 1;
        record(data, {
          action: 'user.enabled',
          target: user.display_name,
          diff: [{ field: 'status', before: 'disabled', after: 'active' }],
        });
      }
      return toUser(data, user);
    });
  }

  unlockUser(id: Id): Promise<User> {
    return this.write((data) => {
      const user = findUser(data, id);
      if (user.locked_until !== null || user.failed_attempts > 0) {
        user.locked_until = null;
        user.failed_attempts = 0;
        user.version += 1;
        record(data, { action: 'user.unlocked', target: user.display_name });
      }
      return toUser(data, user);
    });
  }

  resetUserPassword(id: Id, request: ResetPasswordRequest): Promise<ResetPasswordResponse> {
    return this.write((data) => {
      const user = findUser(data, id);
      if (request.password.mode === 'set') {
        const error = validateNewPassword(request.password.value, this.minLength(data));
        throwIfInvalid(error === null ? [] : [error]);
      }
      user.password_changed_at = tick(data);
      user.must_change_password = request.must_change;
      user.failed_attempts = 0;
      user.locked_until = null;
      user.version += 1;
      record(data, {
        action: 'password_reset',
        target: user.display_name,
        params: { sign_out_devices: String(request.sign_out_devices) },
      });
      return {
        user: toUser(data, user),
        one_time_password: request.password.mode === 'generate' ? generatePassword() : null,
      };
    });
  }

  setUserAccountOrder(id: Id, request: UserAccountOrderRequest, etag: Etag): Promise<UserDetail> {
    return this.write((data) => {
      const requested = new Set<Id>();
      throwIfInvalid(
        request.assignment_ids.flatMap((assignmentId, index) => {
          if (requested.has(assignmentId)) {
            return [{ field: `assignment_ids.${String(index)}`, code: 'invalid' as const }];
          }
          requested.add(assignmentId);
          return [];
        }),
      );
      const user = findUser(data, id);
      requireMatch(etagOf('user', user.id, user.version), etag);
      const entries = accountEntries(data, id);
      const before = entries.map((entry) => entry.assignment_id);
      if (
        requested.size !== before.length ||
        before.some((assignmentId) => !requested.has(assignmentId))
      ) {
        throw problem(409, 'conflict', {
          request_id: REQUEST_ID,
          errors: [{ field: 'assignment_ids', code: 'invalid' }],
        });
      }
      if (before.every((assignmentId, index) => assignmentId === request.assignment_ids[index])) {
        return this.userDetail(data, id);
      }
      request.assignment_ids.forEach((assignmentId, index) => {
        const assignment = data.assignments.find((item) => item.id === assignmentId);
        if (assignment !== undefined && assignment.position !== index + 1) {
          assignment.position = index + 1;
          assignment.version += 1;
          const account = data.accounts.find((item) => item.id === assignment.account_id);
          if (account !== undefined) {
            account.version += 1;
          }
        }
      });
      user.version += 1;
      record(data, {
        action: 'account_order.updated',
        target: user.display_name,
        params: { user: user.display_name },
        diff: [{ field: 'assignment_ids', before, after: [...request.assignment_ids] }],
      });
      return this.userDetail(data, id);
    });
  }

  grantAdminRole(id: Id): Promise<User> {
    return this.write((data) => {
      const user = findUser(data, id);
      if (!user.admin) {
        user.admin = true;
        user.version += 1;
        record(data, {
          action: 'user.role_granted',
          target: user.display_name,
          params: { user: user.display_name, role: 'admin' },
          diff: [{ field: 'roles', before: [], after: ['admin'] }],
        });
      }
      return toUser(data, user);
    });
  }

  revokeAdminRole(id: Id): Promise<User> {
    return this.write((data) => {
      const refusal = revokeRefusal(data.users, ADMIN_ID, id);
      if (refusal !== null) {
        throw problem(409, refusal, { request_id: REQUEST_ID });
      }
      const user = findUser(data, id);
      if (user.admin) {
        user.admin = false;
        user.version += 1;
        record(data, {
          action: 'user.role_revoked',
          target: user.display_name,
          params: { user: user.display_name, role: 'admin' },
          diff: [{ field: 'roles', before: ['admin'], after: [] }],
        });
      }
      return toUser(data, user);
    });
  }

  uploadUserAvatar(id: Id, image: Blob): Promise<UserDetail> {
    return this.write((data) => {
      const user = findUser(data, id);
      if (!AVATAR_TYPES.includes(image.type)) {
        throw problem(415, 'avatar_unsupported_format', { request_id: REQUEST_ID });
      }
      if (image.size > AVATAR_MAX_BYTES) {
        throw problem(413, 'avatar_too_large', { request_id: REQUEST_ID });
      }
      user.avatar = avatarVersion(data);
      return this.userDetail(data, id);
    });
  }

  deleteUserAvatar(id: Id): Promise<UserDetail> {
    return this.write((data) => {
      const user = findUser(data, id);
      delete user.avatar;
      return this.userDetail(data, id);
    });
  }

  userAvatarUrl(id: Id, version: string): string {
    return avatarImage(id, version);
  }

  private groupSummary(data: MockData, group: GroupRecord): GroupSummary {
    const policy = data.policies.get(`group:${group.id}`);
    return {
      id: group.id,
      name: group.name,
      source: group.source,
      member_count: group.member_ids.length,
      line_count: groupLines(data, group).length,
      override_count: policy === undefined ? 0 : Object.keys(policy.settings).length,
      etag: etagOf('group', group.id, group.version),
    };
  }

  private groupDetail(data: MockData, group: GroupRecord): Group {
    return { ...this.groupSummary(data, group), lines: groupLines(data, group) };
  }

  listGroups(query: GroupListQuery): Promise<Page<GroupSummary>> {
    return this.read((data) => {
      const rows = data.groups
        .filter((group) => matches(query.q, group.name))
        .sort((left, right) => left.name.localeCompare(right.name, 'en'));
      const page = paginate(rows, query, 25, true);
      return { ...page, items: page.items.map((group) => this.groupSummary(data, group)) };
    });
  }

  private groupNameErrors(data: MockData, name: string, ownId: Id | null): void {
    const required = validateRequired(name, 'name');
    throwIfInvalid(required === null ? [] : [required]);
    if (
      data.groups.some(
        (group) => group.id !== ownId && group.name.toLowerCase() === name.trim().toLowerCase(),
      )
    ) {
      throw problem(409, 'group_name_taken', {
        request_id: REQUEST_ID,
        errors: [{ field: 'name', code: 'taken' }],
      });
    }
  }

  createGroup(request: CreateGroupRequest, key: IdempotencyKey): Promise<Group> {
    return this.write((data) =>
      once(this.replays.groups, key, request, () => this.insertGroup(data, request)),
    );
  }

  private insertGroup(data: MockData, request: CreateGroupRequest): Group {
    this.groupNameErrors(data, request.name, null);
    const group: GroupRecord = {
      id: nextId(data, 'grp'),
      name: request.name.trim(),
      source: 'local',
      member_ids: [],
      version: 1,
    };
    data.groups.push(group);
    record(data, { action: 'group.created', target: group.name });
    return this.groupDetail(data, group);
  }

  getGroup(id: Id): Promise<Group> {
    return this.read((data) => this.groupDetail(data, findGroup(data, id)));
  }

  updateGroup(id: Id, request: UpdateGroupRequest, etag: Etag): Promise<Group> {
    return this.write((data) => {
      const group = findGroup(data, id);
      requireMatch(etagOf('group', group.id, group.version), etag);
      this.groupNameErrors(data, request.name, id);
      const before = group.name;
      group.name = request.name.trim();
      group.version += 1;
      record(data, {
        action: 'group.updated',
        target: group.name,
        diff: [{ field: 'name', before, after: group.name }],
      });
      return this.groupDetail(data, group);
    });
  }

  deleteGroup(id: Id, etag: Etag): Promise<void> {
    return this.write((data) => {
      const group = findGroup(data, id);
      requireMatch(etagOf('group', group.id, group.version), etag);
      data.groups = data.groups.filter((item) => item.id !== id);
      data.assignments = data.assignments.filter(
        (item) => !(item.assignee.type === 'group' && item.assignee.id === id),
      );
      data.policies.delete(`group:${id}`);
      record(data, { action: 'group.deleted', target: group.name });
    });
  }

  listGroupMembers(id: Id, query: GroupMemberQuery): Promise<Page<UserRef>> {
    return this.read((data) => {
      const group = findGroup(data, id);
      const rows = data.users
        .filter((user) => group.member_ids.includes(user.id))
        .filter((user) => matches(query.q, user.display_name, user.email))
        .sort((left, right) => left.display_name.localeCompare(right.display_name, 'en'));
      const page = paginate(rows, query, 25, true);
      return { ...page, items: page.items.map(userRef) };
    });
  }

  addGroupMember(groupId: Id, userId: Id): Promise<void> {
    return this.write((data) => {
      const group = findGroup(data, groupId);
      findUser(data, userId);
      if (!group.member_ids.includes(userId)) {
        group.member_ids.push(userId);
        record(data, {
          action: 'group.member_added',
          target: group.name,
          params: { user: userId },
        });
      }
    });
  }

  removeGroupMember(groupId: Id, userId: Id): Promise<void> {
    return this.write((data) => {
      const group = findGroup(data, groupId);
      if (group.member_ids.includes(userId)) {
        group.member_ids = group.member_ids.filter((item) => item !== userId);
        record(data, {
          action: 'group.member_removed',
          target: group.name,
          params: { user: userId },
        });
      }
    });
  }

  private serverSummary(data: MockData, server: ServerRecord): SipServerSummary {
    return {
      id: server.id,
      label: server.fields.label,
      domain: server.fields.domain,
      port: server.fields.port,
      transport: server.fields.transport,
      srtp: server.fields.srtp,
      register_expires: server.fields.register_expires,
      credential_mode: server.fields.credential_mode,
      account_count: data.accounts.filter((account) => account.fields.sip_server_id === server.id)
        .length,
      etag: etagOf('server', server.id, server.version),
    };
  }

  private serverDetail(data: MockData, server: ServerRecord): SipServer {
    return {
      ...server.fields,
      id: server.id,
      account_count: this.serverSummary(data, server).account_count,
      created_at: server.created_at,
      updated_at: server.updated_at,
      etag: etagOf('server', server.id, server.version),
    };
  }

  listSipServers(query: PageQuery): Promise<Page<SipServerSummary>> {
    return this.read((data) => {
      const rows = [...data.servers].sort((left, right) =>
        left.fields.label.localeCompare(right.fields.label, 'en'),
      );
      const page = paginate(rows, query, 25, true);
      return { ...page, items: page.items.map((server) => this.serverSummary(data, server)) };
    });
  }

  createSipServer(fields: SipServerFields, key: IdempotencyKey): Promise<SipServer> {
    return this.write((data) =>
      once(this.replays.servers, key, fields, () => this.insertServer(data, fields)),
    );
  }

  private insertServer(data: MockData, fields: SipServerFields): SipServer {
    throwIfInvalid(validateSipServerFields(fields));
    const at = tick(data);
    const server: ServerRecord = {
      id: nextId(data, 'srv'),
      fields: structuredClone(fields),
      created_at: at,
      updated_at: at,
      version: 1,
    };
    data.servers.push(server);
    record(data, { action: 'sip_server.created', target: fields.label });
    return this.serverDetail(data, server);
  }

  getSipServer(id: Id): Promise<SipServer> {
    return this.read((data) => this.serverDetail(data, findServer(data, id)));
  }

  updateSipServer(id: Id, fields: SipServerFields, etag: Etag): Promise<SipServer> {
    return this.write((data) => {
      const server = findServer(data, id);
      requireMatch(etagOf('server', server.id, server.version), etag);
      throwIfInvalid(validateSipServerFields(fields));
      const diff = diffOf(server.fields, fields);
      server.fields = structuredClone(fields);
      server.version += 1;
      server.updated_at = tick(data);
      record(data, { action: 'sip_server.updated', target: fields.label, diff });
      return this.serverDetail(data, server);
    });
  }

  deleteSipServer(id: Id, etag: Etag): Promise<void> {
    return this.write((data) => {
      const server = findServer(data, id);
      requireMatch(etagOf('server', server.id, server.version), etag);
      if (data.accounts.some((account) => account.fields.sip_server_id === id)) {
        throw problem(409, 'sip_server_in_use', { request_id: REQUEST_ID });
      }
      data.servers = data.servers.filter((item) => item.id !== id);
      record(data, { action: 'sip_server.deleted', target: server.fields.label });
    });
  }

  private toAssignment(data: MockData, item: AssignmentRecord): Assignment {
    const assignee =
      item.assignee.type === 'user'
        ? ({
            type: 'user',
            id: item.assignee.id,
            name:
              data.users.find((user) => user.id === item.assignee.id)?.display_name ??
              item.assignee.id,
          } as const)
        : ({
            type: 'group',
            id: item.assignee.id,
            name:
              data.groups.find((group) => group.id === item.assignee.id)?.name ?? item.assignee.id,
            member_count:
              data.groups.find((group) => group.id === item.assignee.id)?.member_ids.length ?? 0,
          } as const);
    return {
      id: item.id,
      assignee,
      position: item.position,
      etag: etagOf('assignment', item.id, item.version),
    };
  }

  private toAccount(data: MockData, account: AccountRecord): SipAccount {
    const server = findServer(data, account.fields.sip_server_id);
    return {
      id: account.id,
      sip_server: {
        id: server.id,
        label: server.fields.label,
        domain: server.fields.domain,
      },
      user: account.fields.user,
      aor: aorOf(data, account),
      auth_user: account.fields.auth_user,
      display_name: account.fields.display_name,
      call_display: account.fields.call_display,
      credential_mode: account.fields.credential_mode,
      password: { set: account.password_set, changed_at: account.password_changed_at },
      assignments: data.assignments
        .filter((item) => item.account_id === account.id)
        .sort((left, right) => left.position - right.position || byteCompare(left.id, right.id))
        .map((item) => this.toAssignment(data, item)),
      created_at: account.created_at,
      updated_at: account.updated_at,
      etag: etagOf('account', account.id, account.version),
    };
  }

  listSipAccounts(query: SipAccountListQuery): Promise<Page<SipAccount>> {
    return this.read((data) => {
      const assigned = new Set(data.assignments.map((item) => item.account_id));
      const rows = data.accounts
        .filter((account) =>
          matches(
            query.q,
            account.fields.display_name,
            account.fields.user,
            account.fields.auth_user,
            aorOf(data, account),
          ),
        )
        .filter(
          (account) =>
            query.sip_server_id === undefined ||
            query.sip_server_id === '' ||
            account.fields.sip_server_id === query.sip_server_id,
        )
        .filter((account) => query.unassigned !== true || !assigned.has(account.id))
        .sort((left, right) =>
          left.fields.display_name.localeCompare(right.fields.display_name, 'en'),
        );
      const page = paginate(rows, query, 25, true);
      return { ...page, items: page.items.map((account) => this.toAccount(data, account)) };
    });
  }

  createSipAccount(request: CreateSipAccountRequest, key: IdempotencyKey): Promise<SipAccount> {
    return this.write((data) =>
      once(this.replays.accounts, key, request, () => this.insertAccount(data, request)),
    );
  }

  private insertAccount(data: MockData, request: CreateSipAccountRequest): SipAccount {
    const errors = validateCreateAccount(request);
    if (!errors.some((error) => error.field === 'sip_server_id')) {
      findServer(data, request.sip_server_id);
    }
    throwIfInvalid(errors);
    if (
      data.accounts.some(
        (account) =>
          account.fields.sip_server_id === request.sip_server_id &&
          account.fields.user === request.user,
      )
    ) {
      throw problem(409, 'conflict', {
        request_id: REQUEST_ID,
        errors: [{ field: 'user', code: 'taken' }],
      });
    }
    const at = tick(data);
    const account: AccountRecord = {
      id: nextId(data, 'acc'),
      fields: {
        sip_server_id: request.sip_server_id,
        user: request.user,
        auth_user: request.auth_user,
        display_name: request.display_name.trim(),
        call_display: request.call_display === '' ? null : request.call_display,
        credential_mode: request.credential_mode,
      },
      password_set: true,
      password_changed_at: at,
      created_at: at,
      updated_at: at,
      version: 1,
    };
    data.accounts.push(account);
    record(data, { action: 'account.created', target: account.fields.display_name });
    return this.toAccount(data, account);
  }

  getSipAccount(id: Id): Promise<SipAccount> {
    return this.read((data) => this.toAccount(data, findAccount(data, id)));
  }

  updateSipAccount(id: Id, request: UpdateSipAccountRequest, etag: Etag): Promise<SipAccount> {
    return this.write((data) => {
      const account = findAccount(data, id);
      requireMatch(etagOf('account', account.id, account.version), etag);
      const errors = validateAccountFields(request);
      if (request.password === '') {
        errors.push({ field: 'password', code: 'required' });
      }
      throwIfInvalid(errors);
      findServer(data, request.sip_server_id);
      const before = { ...account.fields };
      account.fields = {
        sip_server_id: request.sip_server_id,
        user: request.user,
        auth_user: request.auth_user,
        display_name: request.display_name.trim(),
        call_display: request.call_display === '' ? null : request.call_display,
        credential_mode: request.credential_mode,
      };
      const diff = diffOf(before, account.fields);
      account.updated_at = tick(data);
      if (request.password !== undefined) {
        account.password_set = true;
        account.password_changed_at = account.updated_at;
        diff.push({ field: 'password', before: null, after: 'changed' });
      }
      account.version += 1;
      record(data, { action: 'account.updated', target: account.fields.display_name, diff });
      return this.toAccount(data, account);
    });
  }

  deleteSipAccount(id: Id, etag: Etag): Promise<void> {
    return this.write((data) => {
      const account = findAccount(data, id);
      requireMatch(etagOf('account', account.id, account.version), etag);
      data.accounts = data.accounts.filter((item) => item.id !== id);
      data.assignments = data.assignments.filter((item) => item.account_id !== id);
      record(data, { action: 'account.deleted', target: account.fields.display_name });
    });
  }

  createAssignment(
    accountId: Id,
    request: CreateAssignmentRequest,
    key: IdempotencyKey,
    etag: Etag,
  ): Promise<Assignment> {
    return this.write((data) =>
      once(this.replays.assignments, key, { accountId, request }, () =>
        this.insertAssignment(data, accountId, request, etag),
      ),
    );
  }

  private insertAssignment(
    data: MockData,
    accountId: Id,
    request: CreateAssignmentRequest,
    etag: Etag,
  ): Assignment {
    const account = findAccount(data, accountId);
    requireMatch(etagOf('account', account.id, account.version), etag);
    if (!assigneeExists(data, request.assignee)) {
      throw invalid([{ field: 'assignee', code: 'invalid' }]);
    }
    if (
      data.assignments.some(
        (item) =>
          item.account_id === accountId &&
          item.assignee.type === request.assignee.type &&
          item.assignee.id === request.assignee.id,
      )
    ) {
      throw problem(409, 'assignment_exists', { request_id: REQUEST_ID });
    }
    if (
      request.position !== undefined &&
      (!Number.isInteger(request.position) || request.position < 1)
    ) {
      throw invalid([{ field: 'position', code: 'out_of_range' }]);
    }
    const highest = Math.max(
      0,
      ...data.assignments
        .filter(
          (item) =>
            item.assignee.type === request.assignee.type &&
            item.assignee.id === request.assignee.id,
        )
        .map((item) => item.position),
    );
    const created: AssignmentRecord = {
      id: nextId(data, 'asg'),
      account_id: accountId,
      assignee: { ...request.assignee },
      position: request.position ?? highest + 1,
      version: 1,
    };
    data.assignments.push(created);
    account.version += 1;
    record(data, {
      action: 'assignment.created',
      target: account.fields.display_name,
      params: { assignee: request.assignee.id },
    });
    return this.toAssignment(data, created);
  }

  updateAssignment(id: Id, request: UpdateAssignmentRequest, etag: Etag): Promise<Assignment> {
    return this.write((data) => {
      const item = data.assignments.find((assignment) => assignment.id === id);
      if (item === undefined) {
        throw notFound();
      }
      requireMatch(etagOf('assignment', item.id, item.version), etag);
      if (!Number.isInteger(request.position) || request.position < 1) {
        throw invalid([{ field: 'position', code: 'out_of_range' }]);
      }
      item.position = request.position;
      item.version += 1;
      const account = data.accounts.find((entry) => entry.id === item.account_id);
      if (account !== undefined) {
        account.version += 1;
      }
      record(data, {
        action: 'assignment.updated',
        target: account?.fields.display_name ?? null,
        diff: [{ field: 'position', before: null, after: request.position }],
      });
      return this.toAssignment(data, item);
    });
  }

  deleteAssignment(id: Id, etag: Etag): Promise<void> {
    return this.write((data) => {
      const item = data.assignments.find((assignment) => assignment.id === id);
      if (item === undefined) {
        throw notFound();
      }
      requireMatch(etagOf('assignment', item.id, item.version), etag);
      data.assignments = data.assignments.filter((assignment) => assignment.id !== id);
      const account = data.accounts.find((entry) => entry.id === item.account_id);
      if (account !== undefined) {
        account.version += 1;
      }
      record(data, {
        action: 'assignment.deleted',
        target: account?.fields.display_name ?? null,
      });
    });
  }

  private toMethod(data: MockData, method: MethodRecord): AuthMethod {
    return {
      id: method.id,
      type: 'password',
      label: method.label,
      enabled: method.enabled,
      position: method.position,
      user_count: data.users.filter((user) => user.status === 'active').length,
      settings: { ...method.settings },
      etag: etagOf('method', method.id, method.version),
    };
  }

  private methodList(data: MockData): ListResponse<AuthMethod> {
    return {
      items: [...data.methods]
        .sort((left, right) => left.position - right.position)
        .map((method) => this.toMethod(data, method)),
    };
  }

  listAuthMethods(): Promise<ListResponse<AuthMethod>> {
    return this.read((data) => this.methodList(data));
  }

  updateAuthMethod(id: Id, request: UpdateAuthMethodRequest, etag: Etag): Promise<AuthMethod> {
    return this.write((data) => {
      const method = data.methods.find((item) => item.id === id);
      if (method === undefined) {
        throw notFound();
      }
      requireMatch(etagOf('method', method.id, method.version), etag);
      const errors = [
        request.label === undefined ? null : validateRequired(request.label, 'label'),
        ...(request.settings === undefined ? [] : validatePasswordSettings(request.settings)),
      ].filter((error) => error !== null);
      throwIfInvalid(errors);
      const refusal =
        request.enabled === false ? methodDisableRefusal(data.methods, method.id) : null;
      if (refusal !== null) {
        throw problem(409, refusal, { request_id: REQUEST_ID });
      }
      const before = {
        enabled: method.enabled,
        label: method.label,
        ...method.settings,
      };
      if (request.enabled !== undefined) {
        method.enabled = request.enabled;
      }
      if (request.label !== undefined) {
        method.label = request.label.trim();
      }
      if (request.settings !== undefined) {
        method.settings = { ...request.settings };
      }
      method.version += 1;
      record(data, {
        action: 'method.updated',
        target: method.label,
        diff: diffOf(before, { enabled: method.enabled, label: method.label, ...method.settings }),
      });
      return this.toMethod(data, method);
    });
  }

  setAuthMethodOrder(request: AuthMethodOrderRequest): Promise<ListResponse<AuthMethod>> {
    return this.write((data) => {
      const known = new Set(data.methods.map((method) => method.id));
      if (
        request.method_ids.length !== known.size ||
        request.method_ids.some((id) => !known.has(id))
      ) {
        throw invalid([{ field: 'method_ids', code: 'invalid' }]);
      }
      request.method_ids.forEach((id, index) => {
        const method = data.methods.find((item) => item.id === id);
        if (method !== undefined) {
          method.position = index + 1;
          method.version += 1;
        }
      });
      record(data, { action: 'auth_method_order.updated', target: null });
      return this.methodList(data);
    });
  }

  private policyKey(data: MockData, target: PolicyTarget): string {
    if (target.type === 'org') {
      return 'org';
    }
    if (target.id === undefined) {
      throw notFound();
    }
    if (target.type === 'group') {
      findGroup(data, target.id);
    } else {
      findUser(data, target.id);
    }
    return `${target.type}:${target.id}`;
  }

  private policyScope(data: MockData, target: PolicyTarget): PolicyScope {
    if (target.type === 'org') {
      return { type: 'org' };
    }
    const id = target.id ?? '';
    if (target.type === 'group') {
      return { type: 'group', id, name: findGroup(data, id).name };
    }
    return { type: 'user', id, name: findUser(data, id).display_name };
  }

  private layerEntries(
    data: MockData,
    target: PolicyTarget,
    scope: PolicyScope,
    input: PolicyLayerInput,
  ): PolicyLayerEntry[] {
    const stored = (key: string): PolicyLayerInput => {
      const found = data.policies.get(key);
      return found === undefined
        ? { settings: {}, locked_keys: [] }
        : { settings: found.settings, locked_keys: found.locked_keys };
    };
    const org: PolicyLayerEntry = { scope: { type: 'org' }, input: stored('org') };
    if (target.type === 'org') {
      return [{ scope, input }];
    }
    if (target.type === 'group') {
      return [org, { scope, input }];
    }
    const groups = userGroups(data, target.id ?? '').map<PolicyLayerEntry>((group) => ({
      scope: { type: 'group', id: group.id, name: group.name },
      input: stored(`group:${group.id}`),
    }));
    return [org, ...groups, { scope, input }];
  }

  private buildLayer(
    data: MockData,
    target: PolicyTarget,
    input: PolicyLayerInput,
    version: number,
  ): PolicyLayer {
    const scope = this.policyScope(data, target);
    const merged = mergeLayers(this.layerEntries(data, target, scope, input), scope);
    return {
      scope,
      settings: cleanSettings(input.settings),
      locked_keys: POLICY_KEYS.filter((key) => input.locked_keys.includes(key)),
      effective: merged.effective,
      ignored: merged.ignored,
      etag: etagOf('policy', `${scope.type}-${'id' in scope ? scope.id : 'org'}`, version),
    };
  }

  getPolicy(target: PolicyTarget): Promise<PolicyLayer> {
    return this.read((data) => {
      const key = this.policyKey(data, target);
      const stored = data.policies.get(key);
      return this.buildLayer(
        data,
        target,
        { settings: stored?.settings ?? {}, locked_keys: stored?.locked_keys ?? [] },
        stored?.version ?? 0,
      );
    });
  }

  private validateLayer(input: PolicyLayerInput): void {
    const errors = validatePolicySettings(input.settings);
    const unknown = input.locked_keys.filter((key) => !POLICY_KEYS.includes(key));
    if (unknown.length > 0) {
      errors.push({ field: 'locked_keys', code: 'invalid' });
    }
    throwIfInvalid(errors);
  }

  putPolicy(target: PolicyTarget, input: PolicyLayerInput, etag: Etag): Promise<PolicyLayer> {
    return this.write((data) => {
      const key = this.policyKey(data, target);
      const stored: PolicyRecord = data.policies.get(key) ?? {
        settings: {},
        locked_keys: [],
        version: 0,
      };
      const scope = this.policyScope(data, target);
      const current = etagOf(
        'policy',
        `${scope.type}-${'id' in scope ? scope.id : 'org'}`,
        stored.version,
      );
      requireMatch(current, etag);
      this.validateLayer(input);
      const before = stored.settings;
      const next: PolicyRecord = {
        settings: cleanSettings(input.settings),
        locked_keys: POLICY_KEYS.filter((item) => input.locked_keys.includes(item)),
        version: stored.version + 1,
      };
      data.policies.set(key, next);
      record(data, {
        action: 'policy.updated',
        target: scope.type === 'org' ? 'Organisation' : scope.name,
        diff: diffOf(before, next.settings),
      });
      return this.buildLayer(data, target, next, next.version);
    });
  }

  previewPolicy(target: PolicyTarget, input: PolicyLayerInput): Promise<PolicyLayer> {
    return this.read((data) => {
      const key = this.policyKey(data, target);
      this.validateLayer(input);
      return this.buildLayer(data, target, input, data.policies.get(key)?.version ?? 0);
    });
  }

  private toDevice(data: MockData, device: DeviceRecord): Device {
    const user = findUser(data, device.user_id);
    const revoker =
      device.revoked_by === null
        ? undefined
        : data.users.find((item) => item.id === device.revoked_by);
    return {
      id: device.id,
      user: userRef(user),
      platform: device.platform,
      os_version: device.os_version,
      model: device.model,
      app_version: device.app_version,
      core_version: device.core_version,
      status: device.revoked_at === null ? 'active' : 'revoked',
      last_seen: device.last_seen,
      push_registered: device.push_registered,
      revoked_at: device.revoked_at,
      revoked_by: revoker === undefined ? null : userRef(revoker),
      etag: etagOf('device', device.id, device.version),
    };
  }

  listDevices(query: DeviceListQuery): Promise<Page<Device>> {
    return this.read((data) => {
      const rows = data.devices
        .map((device) => this.toDevice(data, device))
        .filter((device) =>
          matches(query.q, device.user.display_name, device.user.email, device.model),
        )
        .filter((device) => query.status === undefined || device.status === query.status)
        .filter(
          (device) =>
            query.platform === undefined ||
            query.platform === '' ||
            device.platform === query.platform,
        )
        .filter((device) => query.user_id === undefined || device.user.id === query.user_id)
        .sort((left, right) => (left.last_seen < right.last_seen ? 1 : -1));
      return paginate(rows, query, 25, true);
    });
  }

  revokeDevice(id: Id): Promise<Device> {
    return this.write((data) => {
      const device = data.devices.find((item) => item.id === id);
      if (device === undefined) {
        throw notFound();
      }
      if (device.revoked_at === null) {
        device.revoked_at = tick(data);
        device.revoked_by = ADMIN_ID;
        device.version += 1;
        const user = findUser(data, device.user_id);
        record(data, {
          action: 'device.revoked',
          target: `${user.display_name} · ${device.model ?? ''}`,
          params: { device: device.model ?? '', user: user.display_name },
        });
      }
      return this.toDevice(data, device);
    });
  }

  private visibleAudit(data: MockData): AuditEntry[] {
    return data.audit.filter((entry) => this.devMode() || entry.action !== 'dev_mode_enabled');
  }

  listAudit(query: AuditQuery): Promise<Page<AuditEntry>> {
    return this.read((data) => {
      const windowMs =
        query.period === '24h'
          ? DAY_MS
          : query.period === '7d'
            ? 7 * DAY_MS
            : query.period === '30d'
              ? 30 * DAY_MS
              : null;
      const from =
        windowMs !== null
          ? data.clock - windowMs
          : query.from === undefined
            ? null
            : Date.parse(query.from);
      const to = query.to === undefined ? null : Date.parse(query.to);
      const rows = this.visibleAudit(data)
        .filter((entry) => from === null || Date.parse(entry.time) >= from)
        .filter((entry) => to === null || Date.parse(entry.time) <= to)
        .filter((entry) => matches(query.q, entry.actor.name, entry.target, entry.action))
        .filter((entry) => query.result === undefined || entry.result === query.result)
        .filter(
          (entry) => query.category === undefined || categoryOf(entry.action) === query.category,
        );
      return paginate(rows, query, 50, false);
    });
  }
}

export function categoryOf(action: string): NonNullable<AuditQuery['category']> {
  if (action.startsWith('auth.')) {
    return 'sign_in';
  }
  if (action.startsWith('device.')) {
    return 'devices';
  }
  if (action.startsWith('credentials.')) {
    return 'credentials';
  }
  if (action === 'server.started' || action === 'dev_mode_enabled') {
    return 'server';
  }
  return 'admin';
}
