import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import type { SecretStoreState } from '../backend/types';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

const EPHEMERAL: SecretStoreState = {
  kind: 'ephemeral',
  backend: 'ephemeral',
  reason: 'missing_entitlement',
};
const MEMORY: SecretStoreState = { kind: 'ephemeral', backend: 'memory', reason: null };
const KEYCHAIN: SecretStoreState = {
  kind: 'login-keychain',
  backend: 'login_keychain',
  reason: null,
};
const SYSTEM: SecretStoreState = {
  kind: 'system',
  backend: 'data_protection_keychain',
  reason: null,
};

function renderWith(
  hash: string,
  secretStore: SecretStoreState | null,
  session: 'needs-sign-in' | 'personal-only',
) {
  window.location.hash = hash;
  return render(
    <App
      backend={new FakeBackend(signInSnapshot({}, { secretStore, session }))}
      showDevTools={false}
    />,
  );
}

describe('secret store banner', () => {
  it('warns on the sign-in screen that an ephemeral store forgets the sign-in', () => {
    renderWith('#/signin', EPHEMERAL, 'needs-sign-in');
    expect(screen.getByText("Hail can't keep your sign-in on this Mac")).toBeInTheDocument();
    expect(screen.getByText(/sign in again every time Hail starts/)).toBeInTheDocument();
    const reason = screen.getByText(
      'This build is not signed with a Developer ID and cannot use the Keychain.',
    );
    expect(reason).toHaveAttribute('title', 'missing_entitlement');
    expect(screen.queryByText(/missing_entitlement/)).toBeNull();
  });

  it('explains an unknown reason in general words and keeps its code in the hint only', () => {
    renderWith('#/signin', { ...EPHEMERAL, reason: 'brand_new_failure' }, 'needs-sign-in');
    const general = screen.getByText('The system secret store is not available.');
    expect(general).toHaveAttribute('title', 'brand_new_failure');
    expect(screen.queryByText(/brand_new_failure/)).toBeNull();
  });

  it('treats a memory store like an ephemeral one without a reason', () => {
    renderWith('#/signin', MEMORY, 'needs-sign-in');
    expect(screen.getByText("Hail can't keep your sign-in on this Mac")).toBeInTheDocument();
    expect(screen.queryByText(/Reason:/)).toBeNull();
  });

  it('tells a developer that the login keychain is in use', () => {
    renderWith('#/signin', KEYCHAIN, 'needs-sign-in');
    expect(screen.getByText('Development keychain in use')).toBeInTheDocument();
    expect(screen.queryByText("Hail can't keep your sign-in on this Mac")).toBeNull();
  });

  it('shows nothing for the system store or before the first snapshot', () => {
    const system = renderWith('#/signin', SYSTEM, 'needs-sign-in');
    expect(
      screen.getByRole('heading', { name: 'Sign in to your organisation' }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Hail can't keep your sign-in on this Mac")).toBeNull();
    expect(screen.queryByText('Development keychain in use')).toBeNull();
    system.unmount();
    renderWith('#/signin', null, 'needs-sign-in');
    expect(
      screen.getByRole('heading', { name: 'Sign in to your organisation' }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Hail can't keep your sign-in on this Mac")).toBeNull();
    expect(screen.queryByText('Development keychain in use')).toBeNull();
  });

  it('is also shown in the main window', () => {
    renderWith('#/keypad', EPHEMERAL, 'personal-only');
    expect(screen.getByText("Hail can't keep your sign-in on this Mac")).toBeInTheDocument();
  });
});
