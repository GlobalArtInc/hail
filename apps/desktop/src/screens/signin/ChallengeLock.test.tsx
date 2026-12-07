import { render, screen } from '@testing-library/react';
import { act } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import type { ChallengeField, SignInState } from '../../backend/types';
import { FakeBackend, signInSnapshot } from '../../test/fakeBackend';

const NOW = 1_700_000_000_000;

const FIELDS: readonly ChallengeField[] = [
  { name: 'password', label: 'Password', kind: 'secret', required: false, options: null },
];

function locked(patch: Partial<SignInState>): Partial<SignInState> {
  return {
    step: 'challenge',
    domain: 'hail.corp.example',
    organisation: 'Corp',
    challenge: { stepId: 'credentials', intro: null, fields: FIELDS },
    failure: 'unavailable',
    ...patch,
  };
}

function renderLocked(patch: Partial<SignInState>): FakeBackend {
  const backend = new FakeBackend(signInSnapshot(locked(patch)));
  window.location.hash = '#/signin';
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

function pass(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}

describe('wait after a temporarily unavailable server', () => {
  beforeEach(() => {
    vi.useFakeTimers({
      toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'],
    });
    vi.setSystemTime(NOW);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('counts down locally and turns the controls on only at the deadline', () => {
    renderLocked({ retryAtMs: NOW + 3000, busy: false });
    const submit = screen.getByRole('button', { name: 'Sign in' });
    expect(screen.getByRole('alert')).toHaveTextContent(
      'hail.corp.example is temporarily unavailable',
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 3 s.');
    expect(submit).toBeDisabled();
    expect(screen.getByLabelText(/Password/)).toBeDisabled();
    pass(1000);
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 2 s.');
    pass(1999);
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 1 s.');
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
    pass(1);
    expect(screen.getByRole('alert')).toHaveTextContent('You can try again now.');
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled();
    expect(screen.getByLabelText(/Password/)).toBeEnabled();
  });

  it('rounds a part of a second up so the controls wait for the whole deadline', () => {
    renderLocked({ retryAtMs: NOW + 2500, busy: false });
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 3 s.');
    pass(2400);
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 1 s.');
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
    pass(100);
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled();
  });

  it('stays off after the deadline while the core still says busy', () => {
    renderLocked({ retryAtMs: NOW + 2000, busy: true });
    pass(5000);
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
  });

  it('keeps back and restart available during the wait', () => {
    renderLocked({ retryAtMs: NOW + 2000, busy: true });
    expect(screen.getByRole('button', { name: 'Other sign-in methods' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Use a different server' })).toBeEnabled();
  });

  it('counts from the time the wait arrives, not from when the form opened', () => {
    const backend = renderLocked({ failure: null, busy: false });
    pass(120_000);
    backend.show(signInSnapshot(locked({ retryAtMs: NOW + 125_000, busy: false })));
    expect(screen.getByRole('alert')).toHaveTextContent('Try again in 5 s.');
  });

  it('does not announce each second to a screen reader', () => {
    renderLocked({ retryAtMs: NOW + 9000, busy: true });
    const counter = screen.getByText('Try again in 9 s.');
    expect(counter).toHaveAttribute('aria-live', 'off');
  });
});
