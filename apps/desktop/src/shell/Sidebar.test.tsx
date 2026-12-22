import { render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { UserProfile } from '../backend/types';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

const LONG_EMAIL = 'a.very.long.mailbox.name.for.a.person@department.subdomain.corp.example';

function user(name: string, email: string): UserProfile {
  return { name, email, server: 'hail.corp.example', organisation: 'Corp', id: null, avatar: null };
}

const USER_ID = '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0001';
const TOKEN = 'h0123456789abcdef';
const PICTURE = 'data:image/png;base64,AAAA';

function side(profile: UserProfile, picture: string | null = null): HTMLElement {
  const backend = new FakeBackend(
    signInSnapshot({ step: 'address' }, { session: 'signed-in', user: profile }),
  );
  vi.spyOn(backend, 'avatarUrl').mockReturnValue(picture);
  window.location.hash = '#/keypad';
  const { container } = render(<App backend={backend} showDevTools={false} />);
  const element = container.querySelector<HTMLElement>('.side-user');
  if (element === null) {
    throw new Error('the sidebar has no user block');
  }
  return element;
}

describe('sidebar user', () => {
  it('shows the name and the email under the avatar of the name', () => {
    const element = side(user('Ana Ribeiro', 'ana@corp.example'));
    expect(element.querySelector('strong')).toHaveTextContent('Ana Ribeiro');
    expect(element.querySelector(':scope > div > span')).toHaveTextContent('ana@corp.example');
    expect(element.querySelector('.avatar')).toHaveTextContent('AR');
    expect(element).not.toHaveTextContent('hail.corp.example');
  });

  it('shows the email alone, with the avatar of its first letter, when the name is empty', () => {
    const element = side(user('', 'ana@corp.example'));
    expect(element.querySelector('strong')).toHaveTextContent('ana@corp.example');
    expect(element.querySelector(':scope > div > span')).toBeNull();
    expect(element.querySelector('.avatar')).toHaveTextContent('A');
    expect(element).not.toHaveTextContent('hail.corp.example');
  });

  it('falls back to the server of the name when the email is unknown', () => {
    const element = side(user('Ana Ribeiro', ''));
    expect(element.querySelector('strong')).toHaveTextContent('Ana Ribeiro');
    expect(element.querySelector(':scope > div > span')).toHaveTextContent('hail.corp.example');
  });

  it('names only the server when neither the name nor the email is known', () => {
    const element = side(user('', ''));
    expect(element).toHaveTextContent('hail.corp.example');
    expect(element.querySelector('strong')).toBeNull();
    expect(element.querySelector('.avatar')).toBeNull();
  });

  it('keeps the full text of a long email in the title', () => {
    const element = side(user('', LONG_EMAIL));
    expect(element.querySelector('strong')).toHaveAttribute('title', LONG_EMAIL);
    const named = side(user('Ana Ribeiro', LONG_EMAIL));
    expect(named.querySelector(':scope > div > span')).toHaveAttribute('title', LONG_EMAIL);
  });
});

describe('sidebar picture', () => {
  it('layers the picture of the profile over the initials', () => {
    const element = side(
      { ...user('Ana Ribeiro', 'ana@corp.example'), id: USER_ID, avatar: TOKEN },
      PICTURE,
    );
    expect(element.querySelector('.avatar img')).toHaveAttribute('src', PICTURE);
    expect(element.querySelector('.avatar')).toHaveTextContent('AR');
  });

  it('asks the backend with the id and the token of the profile', () => {
    const backend = new FakeBackend(
      signInSnapshot(
        { step: 'address' },
        {
          session: 'signed-in',
          user: { ...user('Ana Ribeiro', 'ana@corp.example'), id: USER_ID, avatar: TOKEN },
        },
      ),
    );
    const ask = vi.spyOn(backend, 'avatarUrl').mockReturnValue(PICTURE);
    window.location.hash = '#/keypad';
    render(<App backend={backend} showDevTools={false} />);
    expect(ask).toHaveBeenCalledWith(USER_ID, TOKEN);
  });

  it('keeps the initials and asks nothing when the profile has no token', () => {
    const element = side({ ...user('Ana Ribeiro', 'ana@corp.example'), id: USER_ID }, PICTURE);
    expect(element.querySelector('.avatar img')).toBeNull();
    expect(element.querySelector('.avatar')).toHaveTextContent('AR');
  });

  it('keeps the initials when the backend gives no picture', () => {
    const element = side({
      ...user('Ana Ribeiro', 'ana@corp.example'),
      id: USER_ID,
      avatar: TOKEN,
    });
    expect(element.querySelector('.avatar img')).toBeNull();
    expect(element.querySelector('.avatar')).toHaveTextContent('AR');
  });
});
