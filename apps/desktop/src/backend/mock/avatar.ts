import { isAvatarToken, isAvatarUserId } from '../avatar';

const PICTURE =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mPoWnICAAOyAfciQGHTAAAAAElFTkSuQmCC';

export function mockAvatarUrl(userId: string, token: string): string | null {
  return isAvatarUserId(userId) && isAvatarToken(token) ? PICTURE : null;
}
