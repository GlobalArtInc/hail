import type {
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
  Assignment,
  PageQuery,
} from './contract';

export type SignInMode = 'form' | 'redirect';

export type IdempotencyKey = string;

export interface SignInRequest {
  username: string;
  password: string;
}

export interface PasswordChangeRequest {
  username: string;
  password: string;
  new_password: string;
}

export interface SignInInfo {
  organisation_name: string;
  dev_mode: boolean;
  server_address: string;
  server_version: string | null;
}

export interface AdminApi {
  readonly signInMode: SignInMode;

  getSignInInfo(): Promise<SignInInfo>;
  getSession(): Promise<Session>;
  signIn(request: SignInRequest): Promise<Session>;
  changeInitialPassword(request: PasswordChangeRequest): Promise<Session>;
  redirectToSignIn(): Promise<Session | null>;
  signOut(): Promise<void>;

  getOverview(): Promise<Overview>;

  listUsers(query: UserListQuery): Promise<Page<User>>;
  createUser(request: CreateUserRequest, key: IdempotencyKey): Promise<CreateUserResponse>;
  getUser(id: Id): Promise<UserDetail>;
  updateUser(id: Id, request: UpdateUserRequest, etag: Etag): Promise<User>;
  disableUser(id: Id): Promise<User>;
  enableUser(id: Id): Promise<User>;
  unlockUser(id: Id): Promise<User>;
  resetUserPassword(id: Id, request: ResetPasswordRequest): Promise<ResetPasswordResponse>;
  setUserAccountOrder(id: Id, request: UserAccountOrderRequest, etag: Etag): Promise<UserDetail>;
  grantAdminRole(id: Id): Promise<User>;
  revokeAdminRole(id: Id): Promise<User>;
  uploadUserAvatar(id: Id, image: Blob): Promise<UserDetail>;
  deleteUserAvatar(id: Id): Promise<UserDetail>;
  userAvatarUrl(id: Id, version: string): string;

  listGroups(query: GroupListQuery): Promise<Page<GroupSummary>>;
  createGroup(request: CreateGroupRequest, key: IdempotencyKey): Promise<Group>;
  getGroup(id: Id): Promise<Group>;
  updateGroup(id: Id, request: UpdateGroupRequest, etag: Etag): Promise<Group>;
  deleteGroup(id: Id, etag: Etag): Promise<void>;
  listGroupMembers(id: Id, query: GroupMemberQuery): Promise<Page<UserRef>>;
  addGroupMember(groupId: Id, userId: Id): Promise<void>;
  removeGroupMember(groupId: Id, userId: Id): Promise<void>;

  listSipServers(query: PageQuery): Promise<Page<SipServerSummary>>;
  createSipServer(fields: SipServerFields, key: IdempotencyKey): Promise<SipServer>;
  getSipServer(id: Id): Promise<SipServer>;
  updateSipServer(id: Id, fields: SipServerFields, etag: Etag): Promise<SipServer>;
  deleteSipServer(id: Id, etag: Etag): Promise<void>;

  listSipAccounts(query: SipAccountListQuery): Promise<Page<SipAccount>>;
  createSipAccount(request: CreateSipAccountRequest, key: IdempotencyKey): Promise<SipAccount>;
  getSipAccount(id: Id): Promise<SipAccount>;
  updateSipAccount(id: Id, request: UpdateSipAccountRequest, etag: Etag): Promise<SipAccount>;
  deleteSipAccount(id: Id, etag: Etag): Promise<void>;
  createAssignment(
    accountId: Id,
    request: CreateAssignmentRequest,
    key: IdempotencyKey,
    etag: Etag,
  ): Promise<Assignment>;
  updateAssignment(id: Id, request: UpdateAssignmentRequest, etag: Etag): Promise<Assignment>;
  deleteAssignment(id: Id, etag: Etag): Promise<void>;

  listAuthMethods(): Promise<ListResponse<AuthMethod>>;
  updateAuthMethod(id: Id, request: UpdateAuthMethodRequest, etag: Etag): Promise<AuthMethod>;
  setAuthMethodOrder(request: AuthMethodOrderRequest): Promise<ListResponse<AuthMethod>>;

  getPolicy(target: PolicyTarget): Promise<PolicyLayer>;
  putPolicy(target: PolicyTarget, input: PolicyLayerInput, etag: Etag): Promise<PolicyLayer>;
  previewPolicy(target: PolicyTarget, input: PolicyLayerInput): Promise<PolicyLayer>;

  listDevices(query: DeviceListQuery): Promise<Page<Device>>;
  revokeDevice(id: Id): Promise<Device>;

  listAudit(query: AuditQuery): Promise<Page<AuditEntry>>;
}
