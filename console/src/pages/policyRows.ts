import type {
  AutoUpdate,
  EffectivePolicy,
  ManualAccounts,
  PolicyKey,
  PolicyLayerInput,
  PolicyScope,
  PolicySettings,
  PolicySource,
} from '../api/contract';
import type { MessageKey } from '../i18n';

export type RowControl = 'manual' | 'switch' | 'days' | 'codecs' | 'count' | 'update';

export interface PolicyRow {
  id: string;
  title: MessageKey;
  description: MessageKey;
  code: string;
  keys: readonly PolicyKey[];
  control: RowControl;
}

export const POLICY_ROWS: readonly PolicyRow[] = [
  {
    id: 'manual',
    title: 'console.policies.manual_accounts',
    description: 'console.policies.manual_accounts.desc',
    code: 'manual_accounts',
    keys: ['manual_accounts'],
    control: 'manual',
  },
  {
    id: 'srtp',
    title: 'console.policies.srtp_required',
    description: 'console.policies.srtp_required.desc',
    code: 'srtp_required',
    keys: ['srtp_required'],
    control: 'switch',
  },
  {
    id: 'grace',
    title: 'console.policies.offline_grace',
    description: 'console.policies.offline_grace.desc',
    code: 'offline_grace_days',
    keys: ['offline_grace_days'],
    control: 'days',
  },
  {
    id: 'codecs',
    title: 'console.policies.codecs',
    description: 'console.policies.codecs.desc',
    code: 'codecs.desktop.audio',
    keys: ['codecs.desktop.audio'],
    control: 'codecs',
  },
  {
    id: 'max',
    title: 'console.policies.max_accounts',
    description: 'console.policies.max_accounts.desc',
    code: 'max_accounts',
    keys: ['max_accounts'],
    control: 'count',
  },
  {
    id: 'update',
    title: 'console.policies.auto_update',
    description: 'console.policies.auto_update.desc',
    code: 'auto_update',
    keys: ['auto_update', 'allowed_versions'],
    control: 'update',
  },
  {
    id: 'session',
    title: 'console.policies.session_lifetime',
    description: 'console.policies.session_lifetime.desc',
    code: 'session_lifetime_days',
    keys: ['session_lifetime_days'],
    control: 'days',
  },
];

export const MANUAL_OPTIONS: readonly ManualAccounts[] = ['allow', 'deny', 'allow_domains'];
export const UPDATE_OPTIONS: readonly AutoUpdate[] = ['auto', 'ask', 'paused'];

export function isOverridden(row: PolicyRow, settings: PolicySettings): boolean {
  return row.keys.some((key) => settings[key] !== undefined);
}

export function isRowLocked(row: PolicyRow, locked: readonly PolicyKey[]): boolean {
  return row.keys.every((key) => locked.includes(key));
}

export function withRowLock(
  row: PolicyRow,
  locked: readonly PolicyKey[],
  on: boolean,
): PolicyKey[] {
  const rest = locked.filter((key) => !row.keys.includes(key));
  return on ? [...rest, ...row.keys] : rest;
}

export function withoutRow(row: PolicyRow, input: PolicyLayerInput): PolicyLayerInput {
  const settings: PolicySettings = Object.fromEntries(
    Object.entries(input.settings).filter(([key]) => !row.keys.some((rowKey) => rowKey === key)),
  );
  return { settings, locked_keys: withRowLock(row, input.locked_keys, false) };
}

export function withEffectiveOverride(
  row: PolicyRow,
  input: PolicyLayerInput,
  effective: EffectivePolicy,
): PolicyLayerInput {
  const settings: PolicySettings = { ...input.settings };
  for (const key of row.keys) {
    const value = effective[key].value;
    if (value !== null) {
      Object.assign(settings, { [key]: value });
    }
  }
  if (row.id === 'max' && settings.max_accounts === undefined) {
    settings.max_accounts = 1;
  }
  if (row.id === 'update' && settings.allowed_versions === undefined) {
    settings.allowed_versions = '';
  }
  return { settings, locked_keys: input.locked_keys };
}

export function lockedAbove(
  row: PolicyRow,
  effective: EffectivePolicy,
  scope: PolicyScope,
): PolicyScope | null {
  for (const key of row.keys) {
    const lockedBy = effective[key].locked_by;
    if (lockedBy !== null && !sameScope(lockedBy, scope)) {
      return lockedBy;
    }
  }
  return null;
}

export function sameScope(left: PolicyScope, right: PolicyScope): boolean {
  if (left.type !== right.type) {
    return false;
  }
  if (left.type === 'org' || right.type === 'org') {
    return true;
  }
  return left.id === right.id;
}

export function sourceOf(row: PolicyRow, effective: EffectivePolicy): PolicySource {
  const key = row.keys[0];
  return key === undefined ? { type: 'default' } : effective[key].source;
}
