import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { MockBackend } from '../backend/mock/MockBackend';
import type { HailBackend } from '../backend/types';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

function setCompact(matches: boolean) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => ({
      matches,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
}

function renderWith(backend: HailBackend): void {
  window.location.hash = '#/keypad';
  render(<App backend={backend} showDevTools={false} />);
}

function signedIn(): FakeBackend {
  return new FakeBackend(
    signInSnapshot({ step: 'address' }, { session: 'signed-in', voicemailCount: 2 }),
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('sections outside stage 1', () => {
  it('hides Favourites and Voicemail in the sidebar and ignores their shortcut', () => {
    renderWith(signedIn());
    expect(screen.getByRole('link', { name: /Recents/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Favourites/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Voicemail/ })).not.toBeInTheDocument();
    fireEvent.keyDown(window, { key: '2', metaKey: true });
    expect(window.location.hash).toBe('#/keypad');
  });

  it('hides Favourites and Voicemail in the compact tabs and bar', () => {
    setCompact(true);
    renderWith(signedIn());
    expect(screen.getByRole('link', { name: /Recents/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Favourites/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Voicemail/ })).not.toBeInTheDocument();
  });

  it('keeps them in the mock backend', () => {
    renderWith(new MockBackend('ready'));
    expect(screen.getByRole('link', { name: /Favourites/ })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Voicemail/ })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: '2', metaKey: true });
    expect(window.location.hash).toBe('#/favourites');
  });
});
