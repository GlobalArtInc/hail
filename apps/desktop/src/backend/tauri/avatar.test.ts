import { describe, expect, it, vi } from 'vitest';

const platform = vi.hoisted(() => ({ windows: false }));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string, protocol: string) =>
    platform.windows
      ? ['http://', protocol, '.localhost/', encodeURIComponent(path)].join('')
      : [protocol, '://localhost/', encodeURIComponent(path)].join(''),
}));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: 'main' }),
}));

import { TauriBackend } from './TauriBackend';

const ID = '0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e';
const TOKEN = 'h0123456789abcdef';

describe('tauri avatar url', () => {
  it('points at the avatar scheme of the platform with the user id and the token', () => {
    const backend = new TauriBackend('main');
    platform.windows = false;
    expect(backend.avatarUrl(ID, TOKEN)).toBe(['avatar://localhost/', ID, '/', TOKEN].join(''));
    platform.windows = true;
    expect(backend.avatarUrl(ID, TOKEN)).toBe(
      ['http://avatar.localhost/', ID, '/', TOKEN].join(''),
    );
  });

  it('gives no url for an id or token outside the wire rules', () => {
    const backend = new TauriBackend('main');
    expect(backend.avatarUrl('u1', TOKEN)).toBeNull();
    expect(backend.avatarUrl(ID, '../../etc')).toBeNull();
  });
});
