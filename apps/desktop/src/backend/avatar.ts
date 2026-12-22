export const AVATAR_SCHEME = 'avatar';

const TOKEN = /^[hg][0-9a-f]{16}$/;
const USER_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

export function isAvatarToken(token: string): boolean {
  return TOKEN.test(token);
}

export function isAvatarUserId(userId: string): boolean {
  return USER_ID.test(userId);
}

export function avatarSource(base: string, userId: string, token: string): string | null {
  if (!isAvatarUserId(userId) || !isAvatarToken(token)) {
    return null;
  }
  const root = base.endsWith('/') ? base : `${base}/`;
  return `${root}${userId}/${token}`;
}
