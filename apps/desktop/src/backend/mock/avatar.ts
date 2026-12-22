import { isAvatarToken, isAvatarUserId } from '../avatar';
import type { Contact } from '../types';

const PICTURE =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mPoWnICAAOyAfciQGHTAAAAAElFTkSuQmCC';

export function mockAvatarUrl(userId: string, token: string): string | null {
  return isAvatarUserId(userId) && isAvatarToken(token) ? PICTURE : null;
}

export const MOCK_AVATAR_TOKEN = 'h0123456789abcdef';

export const MOCK_AVATAR_OWN_ID = '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0001';

const MOCK_AVATAR_CONTACT_IDS: Readonly<Record<string, string>> = {
  'c-ana': MOCK_AVATAR_OWN_ID,
  'c-helena': '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0002',
  'c-marcus': '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0003',
  'c-priya': '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0004',
};

export function withMockAvatarIds(contacts: readonly Contact[]): readonly Contact[] {
  return contacts.map((contact) => ({
    ...contact,
    id: MOCK_AVATAR_CONTACT_IDS[contact.id] ?? contact.id,
  }));
}

export function mockAvatarTokenOf(userId: string): string | null {
  return isAvatarUserId(userId) ? MOCK_AVATAR_TOKEN : null;
}
