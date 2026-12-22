import { describe, expect, it } from 'vitest';
import { avatarSource } from './avatar';
import { MockBackend } from './mock/MockBackend';

const ID = '0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e';
const TOKEN = 'h0123456789abcdef';

const REFUSED: readonly (readonly [string, string])[] = [
  [ID, ''],
  [ID, 'H0123456789ABCDEF'],
  [ID, 'x0123456789abcdef'],
  [ID, 'h0123456789abcde'],
  [ID, 'h0123456789abcdef0'],
  [ID, 'h0123456789abcde/'],
  [ID, 'h0123456789abcdé'],
  [ID, 'h0123456789abcdef\n'],
  ['', TOKEN],
  ['../../../../../../../../../../../..', TOKEN],
  [ID.toUpperCase(), TOKEN],
  [ID + '/..', TOKEN],
  ['0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6dé', TOKEN],
  ['a'.repeat(4096), TOKEN],
];

describe('avatar source', () => {
  it('joins the scheme root, the user id and the token on every platform', () => {
    expect(avatarSource('avatar://localhost/', ID, TOKEN)).toBe(
      ['avatar://localhost/', ID, '/', TOKEN].join(''),
    );
    expect(avatarSource('http://avatar.localhost/', ID, 'g0000000000000000')).toBe(
      ['http://avatar.localhost/', ID, '/g0000000000000000'].join(''),
    );
    expect(avatarSource('http://avatar.localhost', ID, TOKEN)).toBe(
      ['http://avatar.localhost/', ID, '/', TOKEN].join(''),
    );
  });

  it('gives no source for a user id or token the core would refuse', () => {
    for (const [userId, token] of REFUSED) {
      expect(avatarSource('avatar://localhost/', userId, token), userId + ' ' + token).toBeNull();
    }
  });

  it('gives a data picture in the mock backend under the same rules', () => {
    const backend = new MockBackend('ready');
    expect(backend.avatarUrl(ID, TOKEN)?.startsWith('data:image/png;base64,')).toBe(true);
    for (const [userId, token] of REFUSED) {
      expect(backend.avatarUrl(userId, token), userId + ' ' + token).toBeNull();
    }
  });
});
