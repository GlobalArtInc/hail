import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import type { UserProfile } from '../backend/types';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

const LONG_EMAIL = 'a.very.long.mailbox.name.for.a.person@department.subdomain.corp.example';

function user(name: string, email: string): UserProfile {
  return { name, email, server: 'hail.corp.example', organisation: 'Corp', id: null, avatar: null };
}

function side(profile: UserProfile): HTMLElement {
  const backend = new FakeBackend(
    signInSnapshot({ step: 'address' }, { session: 'signed-in', user: profile }),
  );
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
