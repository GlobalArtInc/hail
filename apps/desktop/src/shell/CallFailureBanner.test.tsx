import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { MockBackend } from '../backend/mock/MockBackend';
import type { CallFailure, SecretStoreState } from '../backend/types';
import { open, snapshotWith, talking } from '../test/callHarness';
import { CALL_FAILURE_VISIBLE_MS } from './callFailure';

const NUMBER = 'sip:5551234@pbx.example.com';

function failure(overrides: Partial<CallFailure> = {}): CallFailure {
  return {
    seq: 1,
    number: NUMBER,
    accountId: 'sales-line',
    reason: 'rejected',
    status: 404,
    ...overrides,
  };
}

function shown(callFailure: CallFailure | null, hash = '#/keypad') {
  return open(snapshotWith([], { callFailure }), hash);
}

const MESSAGES: readonly (readonly [Partial<CallFailure>, string])[] = [
  [{ status: 404 }, 'The number was not found'],
  [{ status: 484 }, 'The number is incomplete or invalid'],
  [{ status: 401 }, "This account isn't allowed to call this number"],
  [{ status: 403 }, "This account isn't allowed to call this number"],
  [{ status: 407 }, "This account isn't allowed to call this number"],
  [{ reason: 'no-answer', status: 480 }, 'No answer, or the number is unavailable'],
  [{ reason: 'no-answer', status: 408 }, 'No answer, or the number is unavailable'],
  [{ reason: 'busy', status: 486 }, 'The line is busy'],
  [{ reason: 'busy', status: 600 }, 'The line is busy'],
  [{ status: 488 }, 'The call could not agree on audio settings'],
  [{ status: 606 }, 'The call could not agree on audio settings'],
  [{ status: 500 }, 'The phone server is not available, try again later'],
  [{ status: 503 }, 'The phone server is not available, try again later'],
  [{ status: 599 }, 'The phone server is not available, try again later'],
  [{ status: 402 }, 'The phone server refused the call (code 402)'],
  [{ status: 603 }, 'The phone server refused the call (code 603)'],
  [{ reason: 'no-answer', status: null }, 'No answer'],
  [{ reason: 'busy', status: null }, 'The line is busy'],
  [{ reason: 'network', status: null }, 'Network problem, check your connection'],
  [{ reason: 'failed', status: null }, 'The call could not be set up'],
  [{ reason: 'rejected', status: null }, 'The call could not be set up'],
  [{ reason: 'other', status: null }, 'The call ended unexpectedly'],
];

describe('call failure banner', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it.each(MESSAGES)('explains %j as "%s" with the number the user dialled', (change, text) => {
    shown(failure(change));
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent("Call didn't go through");
    expect(alert).toHaveTextContent(`5551234: ${text}`);
    expect(alert).not.toHaveTextContent('sip:');
  });

  it('shows nothing for a snapshot without a failure', () => {
    shown(null);
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('closes with its button and stays closed for the same failure, also on another screen', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const backend = shown(failure());
    await user.click(screen.getByRole('button', { name: 'Dismiss the message about the call' }));
    expect(screen.queryByRole('alert')).toBeNull();

    backend.show({ callFailure: failure() });
    expect(screen.queryByRole('alert')).toBeNull();

    await user.click(screen.getByRole('link', { name: /Recents/ }));
    await waitFor(() => {
      expect(window.location.hash).toBe('#/recents');
    });
    backend.show({ callFailure: failure() });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows a new failure after an earlier one was closed', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const backend = shown(failure());
    await user.click(screen.getByRole('button', { name: 'Dismiss the message about the call' }));
    backend.show({ callFailure: failure({ seq: 2, status: 486, reason: 'busy' }) });
    expect(screen.getByRole('alert')).toHaveTextContent('5551234: The line is busy');
  });

  it('goes away by itself after 12 seconds and does not return', () => {
    const backend = shown(failure());
    act(() => {
      vi.advanceTimersByTime(CALL_FAILURE_VISIBLE_MS - 1);
    });
    expect(screen.getByRole('alert')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(2);
    });
    expect(screen.queryByRole('alert')).toBeNull();
    backend.show({ callFailure: failure() });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('goes away when a new call starts', () => {
    const backend = shown(failure());
    expect(screen.getByRole('alert')).toBeInTheDocument();
    backend.show({ calls: [talking('call-2')], focusedCallId: 'call-2' });
    expect(screen.queryByRole('alert')).toBeNull();
    backend.show({ calls: [], focusedCallId: null });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('stays while a call that was already live goes on', () => {
    const backend = open(snapshotWith([talking('call-1')], { callFailure: failure() }), '#/keypad');
    backend.show({ calls: [talking('call-1', { elapsedSeconds: 70 })] });
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });

  it('stacks under the error banner and the secret store banner', () => {
    const store: SecretStoreState = { kind: 'ephemeral', backend: 'ephemeral', reason: null };
    open(
      snapshotWith([], {
        callFailure: failure(),
        error: { code: 'command-failed', detail: 'refused' },
        secretStore: store,
      }),
      '#/keypad',
    );
    expect(screen.getAllByRole('alert')).toHaveLength(2);
    expect(screen.getByText("That didn't work")).toBeInTheDocument();
    expect(screen.getByText("Call didn't go through")).toBeInTheDocument();
    expect(screen.getByText("Hail can't keep your sign-in on this Mac")).toBeInTheDocument();
  });

  it('shows nothing in the incoming call window', () => {
    shown(failure(), '#/incoming');
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('call failure scenarios of the mock backend', () => {
  it.each([
    ['callfail-404', '5551234: The number was not found'],
    ['callfail-484', '55: The number is incomplete or invalid'],
    ['callfail-403', "900123: This account isn't allowed to call this number"],
    ['callfail-503', '5551234: The phone server is not available, try again later'],
    ['callfail-busy', '4410: The line is busy'],
    ['callfail-no-answer', '4410: No answer'],
    ['callfail-network', '4410: Network problem, check your connection'],
  ])('%s shows "%s"', (scenario, text) => {
    window.location.hash = '#/keypad';
    render(<App backend={new MockBackend(scenario)} showDevTools={false} />);
    expect(screen.getByRole('alert')).toHaveTextContent(text);
  });
});
