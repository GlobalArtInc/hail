import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

describe('revoked session', () => {
  it('has one understood button that acknowledges the revocation', async () => {
    const user = userEvent.setup();
    const backend = new FakeBackend(signInSnapshot({}, { session: 'signed-in', revoked: true }));
    window.location.hash = '#/keypad';
    render(<App backend={backend} showDevTools={false} />);
    const dialog = screen.getByRole('alertdialog', { name: 'You were signed out' });
    expect(dialog).toBeInTheDocument();
    const buttons = screen.getAllByRole('button', { name: 'Understood' });
    expect(buttons).toHaveLength(1);
    await user.click(buttons[0]!);
    expect(backend.call('dismissRevoked')).toHaveBeenCalledOnce();
    expect(backend.call('signOut')).not.toHaveBeenCalled();
  });
});

describe('revoked text', () => {
  it('names the organisation of the session', () => {
    const backend = new FakeBackend(
      signInSnapshot(
        {},
        {
          session: 'signed-in',
          revoked: true,
          user: {
            name: '',
            email: '',
            server: 'hail.corp.example',
            organisation: 'Corp',
            id: null,
            avatar: null,
          },
        },
      ),
    );
    window.location.hash = '#/keypad';
    render(<App backend={backend} showDevTools={false} />);
    const dialog = screen.getByRole('alertdialog', { name: 'You were signed out' });
    expect(dialog).toHaveTextContent('removed this Mac from Corp.');
    expect(dialog).not.toHaveTextContent('Example Corp');
  });

  it('names no organisation when the session has none', () => {
    const backend = new FakeBackend(signInSnapshot({}, { session: 'signed-in', revoked: true }));
    window.location.hash = '#/keypad';
    render(<App backend={backend} showDevTools={false} />);
    const dialog = screen.getByRole('alertdialog', { name: 'You were signed out' });
    expect(dialog).toHaveTextContent('removed this Mac from your organisation.');
  });
});

describe('sign-in from personal-only mode', () => {
  it('stays on the sign-in screen for a user who is not signed in', () => {
    const backend = new FakeBackend(signInSnapshot({}, { session: 'personal-only' }));
    window.location.hash = '#/signin';
    render(<App backend={backend} showDevTools={false} />);
    expect(
      screen.getByRole('heading', { name: 'Sign in to your organisation' }),
    ).toBeInTheDocument();
    expect(window.location.hash).toBe('#/signin');
  });

  it('leaves the sign-in screen once the session is signed in', () => {
    const backend = new FakeBackend(signInSnapshot({}, { session: 'personal-only' }));
    window.location.hash = '#/signin';
    render(<App backend={backend} showDevTools={false} />);
    backend.show({ session: 'signed-in' });
    expect(window.location.hash).not.toBe('#/signin');
  });
});
