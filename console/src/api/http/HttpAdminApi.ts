import type { AdminApi, IdempotencyKey, SignInInfo, SignInMode } from '../adminApi';
import type {
  Assignment,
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
  ListResponse,
  Overview,
  Page,
  PageQuery,
  PolicyLayer,
  PolicyLayerInput,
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
import { ApiError, parseProblem, problem } from '../errors';

export const ADMIN_BASE_PATH = '/api/v1/admin';
export const CSRF_HEADER = 'X-CSRF-Token';
export const IF_MATCH_HEADER = 'If-Match';
export const IDEMPOTENCY_HEADER = 'Idempotency-Key';

type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

interface RequestOptions {
  query?: object;
  body?: unknown;
  image?: Blob;
  etag?: Etag;
  idempotencyKey?: IdempotencyKey;
}

interface EmptyBody {
  kind: 'empty';
}

interface JsonBody {
  kind: 'json';
  value: unknown;
}

interface InvalidBody {
  kind: 'invalid';
}

type ResponseBody = EmptyBody | JsonBody | InvalidBody;

interface Received {
  status: number;
  ok: boolean;
  body: ResponseBody;
}

interface DiscoveryDocument {
  issuer: string;
  name: string;
  dev_mode?: boolean;
}

export interface HttpOptions {
  fetch?: typeof fetch;
  discoveryPath?: string;
  origin?: () => string;
  basePath?: string;
  navigate?: (url: string) => void;
}

const MUTATING: readonly Method[] = ['POST', 'PUT', 'PATCH', 'DELETE'];

function bodyValue(body: ResponseBody): unknown {
  return body.kind === 'json' ? body.value : null;
}

function isCsrfRejection(method: Method, received: Received): boolean {
  return (
    MUTATING.includes(method) &&
    received.status === 403 &&
    parseProblem(bodyValue(received.body), received.status).code === 'csrf_invalid'
  );
}

function queryString(query: object | undefined): string {
  if (query === undefined) {
    return '';
  }
  const params = new URLSearchParams();
  for (const [key, raw] of Object.entries(query)) {
    const value: unknown = raw;
    if (typeof value === 'string' ? value !== '' : typeof value === 'number') {
      params.set(key, String(value));
    } else if (typeof value === 'boolean') {
      params.set(key, String(value));
    }
  }
  const text = params.toString();
  return text === '' ? '' : `?${text}`;
}

function parseDiscovery(value: unknown): DiscoveryDocument | null {
  if (typeof value !== 'object' || value === null || !('issuer' in value) || !('name' in value)) {
    return null;
  }
  const { issuer, name } = value;
  if (typeof issuer !== 'string' || typeof name !== 'string') {
    return null;
  }
  return { issuer, name, dev_mode: 'dev_mode' in value && value.dev_mode === true };
}

function hostOf(url: string): string | null {
  try {
    return new URL(url).host;
  } catch {
    return null;
  }
}

function segment(value: string): string {
  return encodeURIComponent(value);
}

function policyPath(target: PolicyTarget): string {
  if (target.type === 'org') {
    return '/policies/org';
  }
  return `/policies/${target.type === 'group' ? 'groups' : 'users'}/${segment(target.id ?? '')}`;
}

export class HttpAdminApi implements AdminApi {
  readonly signInMode: SignInMode = 'redirect';

  private readonly fetcher: typeof fetch;
  private readonly basePath: string;
  private readonly discoveryPath: string;
  private readonly origin: () => string;
  private readonly navigate: (url: string) => void;
  private csrfToken: string | null = null;

  constructor(options: HttpOptions = {}) {
    this.fetcher = options.fetch ?? ((input, init) => fetch(input, init));
    this.basePath = options.basePath ?? ADMIN_BASE_PATH;
    this.discoveryPath = options.discoveryPath ?? '/.well-known/hail';
    this.origin = options.origin ?? ((): string => window.location.origin);
    this.navigate =
      options.navigate ??
      ((url: string): void => {
        window.location.assign(url);
      });
  }

  private async send(method: Method, path: string, options: RequestOptions): Promise<Response> {
    const headers = new Headers({ Accept: 'application/json, application/problem+json' });
    if (options.body !== undefined) {
      headers.set('Content-Type', 'application/json');
    }
    if (options.image !== undefined) {
      headers.set('Content-Type', options.image.type);
    }
    if (MUTATING.includes(method)) {
      if (this.csrfToken === null) {
        await this.getSession();
      }
      if (this.csrfToken === null) {
        throw problem(403, 'csrf_invalid');
      }
      headers.set(CSRF_HEADER, this.csrfToken);
    }
    if (options.etag !== undefined) {
      headers.set(IF_MATCH_HEADER, options.etag);
    }
    if (options.idempotencyKey !== undefined) {
      headers.set(IDEMPOTENCY_HEADER, options.idempotencyKey);
    }
    const init: RequestInit = { method, headers, credentials: 'same-origin' };
    if (options.body !== undefined) {
      init.body = JSON.stringify(options.body);
    }
    if (options.image !== undefined) {
      init.body = options.image;
    }
    try {
      return await this.fetcher(`${this.basePath}${path}${queryString(options.query)}`, init);
    } catch {
      throw problem(0, 'network_error');
    }
  }

  private async receive(method: Method, path: string, options: RequestOptions): Promise<Received> {
    const response = await this.send(method, path, options);
    const received = { status: response.status, ok: response.ok };
    if (response.status === 204) {
      return { ...received, body: { kind: 'empty' } };
    }
    try {
      const value: unknown = await response.json();
      return { ...received, body: { kind: 'json', value } };
    } catch {
      return { ...received, body: { kind: 'invalid' } };
    }
  }

  private async exchange(method: Method, path: string, options: RequestOptions): Promise<Received> {
    const first = await this.receive(method, path, options);
    if (!isCsrfRejection(method, first)) {
      return first;
    }
    this.csrfToken = null;
    await this.getSession();
    return this.receive(method, path, options);
  }

  private async succeed(method: Method, path: string, options: RequestOptions): Promise<Received> {
    const received = await this.exchange(method, path, options);
    if (!received.ok) {
      throw new ApiError(parseProblem(bodyValue(received.body), received.status));
    }
    return received;
  }

  private async request<T>(method: Method, path: string, options: RequestOptions = {}): Promise<T> {
    const received = await this.succeed(method, path, options);
    if (received.body.kind !== 'json' || received.body.value === null) {
      throw problem(received.status, 'invalid_response');
    }
    return received.body.value as T;
  }

  private async requestVoid(
    method: Method,
    path: string,
    options: RequestOptions = {},
  ): Promise<void> {
    await this.succeed(method, path, options);
  }

  async getSignInInfo(): Promise<SignInInfo> {
    let response: Response;
    try {
      response = await this.fetcher(this.discoveryPath, {
        headers: { Accept: 'application/json' },
        credentials: 'same-origin',
      });
    } catch {
      throw problem(0, 'network_error');
    }
    if (!response.ok) {
      throw new ApiError(parseProblem(null, response.status));
    }
    let value: unknown;
    try {
      value = await response.json();
    } catch {
      throw problem(response.status, 'invalid_response');
    }
    const document = parseDiscovery(value);
    const address = document === null ? null : hostOf(document.issuer);
    if (document === null || address === null) {
      throw problem(response.status, 'invalid_response');
    }
    return {
      organisation_name: document.name,
      dev_mode: document.dev_mode === true,
      server_address: address,
      server_version: null,
    };
  }

  async getSession(): Promise<Session> {
    const session = await this.request<Session>('GET', '/session');
    const token: unknown = session.csrf_token;
    if (typeof token !== 'string' || token === '') {
      this.csrfToken = null;
      throw problem(502, 'invalid_response');
    }
    this.csrfToken = token;
    return session;
  }

  signIn(): Promise<Session> {
    return Promise.reject(problem(400, 'sign_in_uses_redirect'));
  }

  changeInitialPassword(): Promise<Session> {
    return Promise.reject(problem(400, 'sign_in_uses_redirect'));
  }

  async redirectToSignIn(): Promise<Session | null> {
    try {
      return await this.getSession();
    } catch (error) {
      if (error instanceof ApiError && error.problem.sign_in_url !== undefined) {
        this.navigate(this.sameOriginTarget(error.problem.sign_in_url));
        return null;
      }
      throw error;
    }
  }

  private sameOriginTarget(url: string): string {
    const origin = this.origin();
    if (url.trim() === '' || url.includes('\\')) {
      throw problem(400, 'unsafe_sign_in_url');
    }
    let target: URL;
    try {
      target = new URL(url, origin);
    } catch {
      throw problem(400, 'unsafe_sign_in_url');
    }
    const schemeAllowed = target.protocol === 'https:' || target.protocol === 'http:';
    const singleSlash = target.pathname.startsWith('/') && !target.pathname.startsWith('//');
    if (
      !schemeAllowed ||
      target.origin !== origin ||
      !singleSlash ||
      target.pathname.includes('\\')
    ) {
      throw problem(400, 'unsafe_sign_in_url');
    }
    return target.href;
  }

  async signOut(): Promise<void> {
    await this.requestVoid('POST', '/session/sign-out');
    this.csrfToken = null;
  }

  getOverview(): Promise<Overview> {
    return this.request('GET', '/overview');
  }

  listUsers(query: UserListQuery): Promise<Page<User>> {
    return this.request('GET', '/users', { query });
  }

  createUser(request: CreateUserRequest, key: IdempotencyKey): Promise<CreateUserResponse> {
    return this.request('POST', '/users', { body: request, idempotencyKey: key });
  }

  getUser(id: Id): Promise<UserDetail> {
    return this.request('GET', `/users/${segment(id)}`);
  }

  updateUser(id: Id, request: UpdateUserRequest, etag: Etag): Promise<User> {
    return this.request('PATCH', `/users/${segment(id)}`, { body: request, etag });
  }

  disableUser(id: Id): Promise<User> {
    return this.request('POST', `/users/${segment(id)}/disable`);
  }

  enableUser(id: Id): Promise<User> {
    return this.request('POST', `/users/${segment(id)}/enable`);
  }

  unlockUser(id: Id): Promise<User> {
    return this.request('POST', `/users/${segment(id)}/unlock`);
  }

  resetUserPassword(id: Id, request: ResetPasswordRequest): Promise<ResetPasswordResponse> {
    return this.request('POST', `/users/${segment(id)}/reset-password`, { body: request });
  }

  setUserAccountOrder(id: Id, request: UserAccountOrderRequest, etag: Etag): Promise<UserDetail> {
    return this.request('PUT', `/users/${segment(id)}/account-order`, { body: request, etag });
  }

  grantAdminRole(id: Id): Promise<User> {
    return this.request('PUT', `/users/${segment(id)}/roles/admin`);
  }

  revokeAdminRole(id: Id): Promise<User> {
    return this.request('DELETE', `/users/${segment(id)}/roles/admin`);
  }

  uploadUserAvatar(id: Id, image: Blob): Promise<UserDetail> {
    return this.request('PUT', `/users/${segment(id)}/avatar`, { image });
  }

  deleteUserAvatar(id: Id): Promise<UserDetail> {
    return this.request('DELETE', `/users/${segment(id)}/avatar`);
  }

  userAvatarUrl(id: Id, version: string): string {
    return `${this.basePath}/users/${segment(id)}/avatar?v=${encodeURIComponent(version)}`;
  }

  listGroups(query: GroupListQuery): Promise<Page<GroupSummary>> {
    return this.request('GET', '/groups', { query });
  }

  createGroup(request: CreateGroupRequest, key: IdempotencyKey): Promise<Group> {
    return this.request('POST', '/groups', { body: request, idempotencyKey: key });
  }

  getGroup(id: Id): Promise<Group> {
    return this.request('GET', `/groups/${segment(id)}`);
  }

  updateGroup(id: Id, request: UpdateGroupRequest, etag: Etag): Promise<Group> {
    return this.request('PATCH', `/groups/${segment(id)}`, { body: request, etag });
  }

  deleteGroup(id: Id, etag: Etag): Promise<void> {
    return this.requestVoid('DELETE', `/groups/${segment(id)}`, { etag });
  }

  listGroupMembers(id: Id, query: GroupMemberQuery): Promise<Page<UserRef>> {
    return this.request('GET', `/groups/${segment(id)}/members`, { query });
  }

  addGroupMember(groupId: Id, userId: Id): Promise<void> {
    return this.requestVoid('PUT', `/groups/${segment(groupId)}/members/${segment(userId)}`);
  }

  removeGroupMember(groupId: Id, userId: Id): Promise<void> {
    return this.requestVoid('DELETE', `/groups/${segment(groupId)}/members/${segment(userId)}`);
  }

  listSipServers(query: PageQuery): Promise<Page<SipServerSummary>> {
    return this.request('GET', '/sip-servers', { query });
  }

  createSipServer(fields: SipServerFields, key: IdempotencyKey): Promise<SipServer> {
    return this.request('POST', '/sip-servers', { body: fields, idempotencyKey: key });
  }

  getSipServer(id: Id): Promise<SipServer> {
    return this.request('GET', `/sip-servers/${segment(id)}`);
  }

  updateSipServer(id: Id, fields: SipServerFields, etag: Etag): Promise<SipServer> {
    return this.request('PUT', `/sip-servers/${segment(id)}`, { body: fields, etag });
  }

  deleteSipServer(id: Id, etag: Etag): Promise<void> {
    return this.requestVoid('DELETE', `/sip-servers/${segment(id)}`, { etag });
  }

  listSipAccounts(query: SipAccountListQuery): Promise<Page<SipAccount>> {
    return this.request('GET', '/sip-accounts', { query });
  }

  createSipAccount(request: CreateSipAccountRequest, key: IdempotencyKey): Promise<SipAccount> {
    return this.request('POST', '/sip-accounts', { body: request, idempotencyKey: key });
  }

  getSipAccount(id: Id): Promise<SipAccount> {
    return this.request('GET', `/sip-accounts/${segment(id)}`);
  }

  updateSipAccount(id: Id, request: UpdateSipAccountRequest, etag: Etag): Promise<SipAccount> {
    return this.request('PUT', `/sip-accounts/${segment(id)}`, { body: request, etag });
  }

  deleteSipAccount(id: Id, etag: Etag): Promise<void> {
    return this.requestVoid('DELETE', `/sip-accounts/${segment(id)}`, { etag });
  }

  createAssignment(
    accountId: Id,
    request: CreateAssignmentRequest,
    key: IdempotencyKey,
    etag: Etag,
  ): Promise<Assignment> {
    return this.request('POST', `/sip-accounts/${segment(accountId)}/assignments`, {
      body: request,
      idempotencyKey: key,
      etag,
    });
  }

  updateAssignment(id: Id, request: UpdateAssignmentRequest, etag: Etag): Promise<Assignment> {
    return this.request('PATCH', `/assignments/${segment(id)}`, { body: request, etag });
  }

  deleteAssignment(id: Id, etag: Etag): Promise<void> {
    return this.requestVoid('DELETE', `/assignments/${segment(id)}`, { etag });
  }

  listAuthMethods(): Promise<ListResponse<AuthMethod>> {
    return this.request('GET', '/auth-methods');
  }

  updateAuthMethod(id: Id, request: UpdateAuthMethodRequest, etag: Etag): Promise<AuthMethod> {
    return this.request('PATCH', `/auth-methods/${segment(id)}`, { body: request, etag });
  }

  setAuthMethodOrder(request: AuthMethodOrderRequest): Promise<ListResponse<AuthMethod>> {
    return this.request('PUT', '/auth-methods/order', { body: request });
  }

  getPolicy(target: PolicyTarget): Promise<PolicyLayer> {
    return this.request('GET', policyPath(target));
  }

  putPolicy(target: PolicyTarget, input: PolicyLayerInput, etag: Etag): Promise<PolicyLayer> {
    return this.request('PUT', policyPath(target), { body: input, etag });
  }

  previewPolicy(target: PolicyTarget, input: PolicyLayerInput): Promise<PolicyLayer> {
    return this.request('POST', `${policyPath(target)}/preview`, { body: input });
  }

  listDevices(query: DeviceListQuery): Promise<Page<Device>> {
    return this.request('GET', '/devices', { query });
  }

  revokeDevice(id: Id): Promise<Device> {
    return this.request('POST', `/devices/${segment(id)}/revoke`);
  }

  listAudit(query: AuditQuery): Promise<Page<AuditEntry>> {
    return this.request('GET', '/audit', { query });
  }
}
