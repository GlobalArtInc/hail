import type { User } from '../api/contract';
import { t } from '../i18n';
import { Badge } from './Display';

export type UserState = 'disabled' | 'locked' | 'must_change' | 'active';

export function userState(
  user: Pick<User, 'status' | 'locked_until' | 'must_change_password'>,
): UserState {
  if (user.status === 'disabled') {
    return 'disabled';
  }
  if (user.locked_until !== null) {
    return 'locked';
  }
  return user.must_change_password ? 'must_change' : 'active';
}

export interface UserStatusBadgeProps {
  user: Pick<User, 'status' | 'locked_until' | 'must_change_password'>;
}

export function UserStatusBadge({ user }: UserStatusBadgeProps) {
  switch (userState(user)) {
    case 'disabled':
      return <Badge icon="x">{t('console.status.disabled')}</Badge>;
    case 'locked':
      return (
        <Badge tone="danger" icon="lock">
          {t('console.status.locked')}
        </Badge>
      );
    case 'must_change':
      return (
        <Badge tone="warning" icon="key">
          {t('console.status.must_change')}
        </Badge>
      );
    case 'active':
      return (
        <Badge tone="success" icon="check">
          {t('console.status.active')}
        </Badge>
      );
  }
}
