import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import type { UserProfile } from '../../backend/types';
import { FakeBackend, signInSnapshot } from '../../test/fakeBackend';

const SERVER_ONLY: UserProfile = {
  name: '',
  email: '',
  server: 'hail.corp.example',
  organisation: 'Corp',
  id: null,
  avatar: null,
};

function renderSettings(user: UserProfile | null): FakeBackend {
  const backend = new FakeBackend(signInSnapshot({}, { session: 'signed-in', user }));
  window.location.hash = '#/settings/accounts';
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('sign out of a core session', () => {
  it('signs out after confirming, when only the server is known', async () => {
    const user = userEvent.setup();
    const backend = renderSettings(SERVER_ONLY);
    expect(screen.getByText('Signed in to hail.corp.example')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    const dialog = screen.getByRole('alertdialog', { name: 'Sign out of Corp?' });
    expect(backend.call('signOut')).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Sign out' }));
    expect(backend.call('signOut')).toHaveBeenCalledOnce();
  });

  it('stays reachable when the server could not be reached at start', async () => {
    const user = userEvent.setup();
    const backend = renderSettings(null);
    expect(screen.getByText('Signed in to your organisation')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    const dialog = screen.getByRole('alertdialog', { name: 'Sign out of your organisation?' });
    await user.click(within(dialog).getByRole('button', { name: 'Sign out' }));
    expect(backend.call('signOut')).toHaveBeenCalledOnce();
  });

  it('offers the sign-in again to a user without a server', async () => {
    const user = userEvent.setup();
    const backend = new FakeBackend(signInSnapshot({}, { session: 'personal-only' }));
    window.location.hash = '#/settings/accounts';
    render(<App backend={backend} showDevTools={false} />);
    expect(screen.queryByRole('button', { name: 'Sign out…' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Sign in…' }));
    expect(window.location.hash).toBe('#/signin');
  });
});
