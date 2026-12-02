import type {
  AssigneeKey,
  AuditEntry,
  CredentialMode,
  GroupSource,
  Id,
  PasswordSettings,
  PolicyKey,
  PolicySettings,
  SipAccountFields,
  SipServerFields,
  Timestamp,
  UserAttributes,
  UserStatus,
} from '../contract';

export interface UserRecord {
  id: Id;
  email: string;
  display_name: string;
  status: UserStatus;
  locked_until: Timestamp | null;
  must_change_password: boolean;
  attributes: UserAttributes;
  created_at: Timestamp;
  password_changed_at: Timestamp | null;
  failed_attempts: number;
  last_sign_in: Timestamp | null;
  version: number;
}

export interface GroupRecord {
  id: Id;
  name: string;
  source: GroupSource;
  member_ids: Id[];
  version: number;
}

export interface ServerRecord {
  id: Id;
  fields: SipServerFields;
  created_at: Timestamp;
  updated_at: Timestamp;
  version: number;
}

export interface AccountRecord {
  id: Id;
  fields: SipAccountFields;
  credential_mode: CredentialMode;
  password_set: boolean;
  password_changed_at: Timestamp | null;
  created_at: Timestamp;
  updated_at: Timestamp;
  version: number;
}

export interface AssignmentRecord {
  id: Id;
  account_id: Id;
  assignee: AssigneeKey;
  position: number;
  version: number;
}

export interface MethodRecord {
  id: Id;
  label: string;
  enabled: boolean;
  position: number;
  settings: PasswordSettings;
  version: number;
}

export interface DeviceRecord {
  id: Id;
  user_id: Id;
  platform: string;
  os_version: string | null;
  model: string | null;
  app_version: string;
  core_version: string;
  revoked_at: Timestamp | null;
  revoked_by: Id | null;
  last_seen: Timestamp;
  push_registered: boolean;
  version: number;
}

export interface PolicyRecord {
  settings: PolicySettings;
  locked_keys: PolicyKey[];
  version: number;
}

export interface MockData {
  users: UserRecord[];
  groups: GroupRecord[];
  servers: ServerRecord[];
  accounts: AccountRecord[];
  assignments: AssignmentRecord[];
  methods: MethodRecord[];
  devices: DeviceRecord[];
  policies: Map<string, PolicyRecord>;
  audit: AuditEntry[];
  counter: number;
  clock: number;
}
