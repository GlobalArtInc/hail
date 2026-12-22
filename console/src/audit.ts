import type { AuditEntry } from './api/contract';
import { t } from './i18n';
import type { MessageKey } from './i18n';

const ACTION_KEYS: Record<string, MessageKey> = {
  'auth.sign_in': 'console.audit.action.sign_in',
  'auth.sign_in_failed': 'console.audit.action.sign_in_failed',
  'auth.token_reuse': 'console.audit.action.token_reuse',
  'auth.password_changed': 'console.audit.action.password_changed',
  'credentials.delivered': 'console.audit.action.credentials',
  'device.revoked': 'console.audit.action.device_revoked',
  'server.started': 'console.audit.action.server_start',
  dev_mode_enabled: 'console.audit.action.dev_mode',
  'user.created': 'console.audit.action.user_created',
  'user.updated': 'console.audit.action.user_updated',
  'user.disabled': 'console.audit.action.user_disabled',
  'user.enabled': 'console.audit.action.user_enabled',
  password_reset: 'console.audit.action.password_reset',
  'user.unlocked': 'console.audit.action.user_unlocked',
  'user.role_granted': 'console.audit.action.role_granted',
  'user.role_revoked': 'console.audit.action.role_revoked',
  'account_order.updated': 'console.audit.action.account_order',
  'group.created': 'console.audit.action.group_changed',
  'group.updated': 'console.audit.action.group_changed',
  'group.deleted': 'console.audit.action.group_changed',
  'group.member_added': 'console.audit.action.group_changed',
  'group.member_removed': 'console.audit.action.group_changed',
  'sip_server.created': 'console.audit.action.sip_server_updated',
  'sip_server.updated': 'console.audit.action.sip_server_updated',
  'sip_server.deleted': 'console.audit.action.sip_server_updated',
  'account.created': 'console.audit.action.account_changed',
  'account.updated': 'console.audit.action.account_changed',
  'account.deleted': 'console.audit.action.account_changed',
  'assignment.created': 'console.audit.action.assignment_changed',
  'assignment.updated': 'console.audit.action.assignment_changed',
  'assignment.deleted': 'console.audit.action.assignment_changed',
  'user.avatar_set': 'console.audit.action.avatar_set',
  'user.avatar_cleared': 'console.audit.action.avatar_cleared',
  'method.updated': 'console.audit.action.method_changed',
  'auth_method_order.updated': 'console.audit.action.method_order',
  'policy.updated': 'console.audit.action.policy_updated',
};

export function isKnownAuditAction(action: string): boolean {
  return Object.hasOwn(ACTION_KEYS, action);
}

export function auditActionLabel(entry: AuditEntry): string {
  const key = isKnownAuditAction(entry.action) ? ACTION_KEYS[entry.action] : undefined;
  if (key === undefined) {
    return t('console.audit.action.unknown');
  }
  const params = entry.details.params;
  return t(key, {
    device: params.device ?? entry.target ?? '',
    account: params.account ?? entry.target ?? '',
    value: params.value ?? '',
  });
}

export function auditActorLabel(entry: AuditEntry): string {
  if (entry.actor.type === 'server') {
    return t('console.audit.actor.server');
  }
  if (entry.actor.type === 'unknown' || entry.actor.name === null) {
    return t('console.audit.actor.unknown');
  }
  return entry.actor.name;
}

export function auditTargetLabel(entry: AuditEntry): string {
  if (entry.action === 'dev_mode_enabled') {
    return t('console.audit.dev_mode.target', { value: entry.details.params.value ?? '' });
  }
  return entry.target ?? '—';
}
