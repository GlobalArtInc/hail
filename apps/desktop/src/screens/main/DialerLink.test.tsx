import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { baseSnapshot } from '../../backend/mock/fixtures';
import { MockBackend } from '../../backend/mock/MockBackend';
import type { DialPrefillPayload } from '../../backend/tauri/contract';
import { open, snapshotWith, talking } from '../../test/callHarness';

const native = vi.hoisted(() => ({
  take: vi.fn(),
  hints: [] as (() => void)[],
}));

vi.mock('../../backend/tauri/native', () => ({
  takeDialPrefill: () => native.take() as Promise<unknown>,
  onDialPrefill: (hint: () => void) => {
    native.hints.push(hint);
    return Promise.resolve(() => undefined);
  },
}));

function link(target: string, display = target): unknown {
  const prefill: DialPrefillPayload = { kind: 'number', target, display };
  return { ok: true, prefill };
}

const NOTHING = { ok: true, prefill: null };
const NUMBER = { name: 'Number or name' };

beforeEach(() => {
  native.take.mockReset();
  native.take.mockResolvedValue(NOTHING);
  native.hints.length = 0;
});

describe('dialer filled from a dial link', () => {
  it('shows the number for confirmation and never calls by itself', async () => {
    native.take.mockResolvedValue(link('+15550142', '+1 555 0142'));
    const backend = open(snapshotWith([]), '#/keypad');
    const field = await screen.findByRole('combobox', NUMBER);
    await waitFor(() => {
      expect(field).toHaveValue('+15550142');
    });
    expect(screen.getByText('Number from a link')).toBeInTheDocument();
    expect(screen.getByText(/Check \+1 555 0142, then press Call/)).toBeInTheDocument();
    expect(field).toHaveFocus();
    expect(backend.call('placeCall')).not.toHaveBeenCalled();
  });

  it('calls only on the click, with the link number and the chosen account', async () => {
    const user = userEvent.setup();
    native.take.mockResolvedValue(link('+15550142'));
    const backend = open(snapshotWith([]), '#/keypad');
    await waitFor(() => {
      expect(screen.getByRole('combobox', NUMBER)).toHaveValue('+15550142');
    });
    await user.click(screen.getByRole('button', { name: 'Call' }));
    expect(backend.call('placeCall')).toHaveBeenCalledTimes(1);
    expect(backend.call('placeCall').mock.calls[0]).toEqual([
      'acc-sales-line',
      { name: null, number: '+15550142', extension: null },
    ]);
    expect(screen.queryByText('Number from a link')).not.toBeInTheDocument();
  });

  it('dials the number of the link even when a contact matches it', async () => {
    const user = userEvent.setup();
    native.take.mockResolvedValue(link('+15550142'));
    const [first] = baseSnapshot().contacts;
    const contact = { ...first!, extension: '3012', mobile: '+15550142' };
    const backend = open(snapshotWith([], { contacts: [contact] }), '#/keypad');
    await waitFor(() => {
      expect(screen.getByRole('combobox', NUMBER)).toHaveValue('+15550142');
    });
    expect(screen.getByRole('listbox', { name: 'Matches' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Call' }));
    expect(backend.call('placeCall').mock.calls[0]?.[1]).toEqual({
      name: null,
      number: '+15550142',
      extension: null,
    });
  });

  it('takes a link that arrives later and replaces the earlier one', async () => {
    const backend = open(snapshotWith([]), '#/keypad');
    await waitFor(() => {
      expect(native.hints).toHaveLength(1);
    });
    native.take.mockResolvedValue(link('sip:ana@example.org'));
    await act(async () => {
      native.hints[0]?.();
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(screen.getByRole('combobox', NUMBER)).toHaveValue('sip:ana@example.org');
    });
    expect(backend.call('placeCall')).not.toHaveBeenCalled();
  });

  it('drops the confirmation once the number is edited', async () => {
    const user = userEvent.setup();
    native.take.mockResolvedValue(link('+15550142'));
    open(snapshotWith([]), '#/keypad');
    await waitFor(() => {
      expect(screen.getByRole('combobox', NUMBER)).toHaveValue('+15550142');
    });
    await user.type(screen.getByRole('combobox', NUMBER), '9');
    expect(screen.queryByText('Number from a link')).not.toBeInTheDocument();
  });

  it('says so when the link cannot be read, and fills nothing', async () => {
    native.take.mockResolvedValue({ ok: false, code: 'failed' });
    const backend = open(snapshotWith([]), '#/keypad');
    expect(await screen.findByText(/couldn't read that link/)).toBeInTheDocument();
    expect(screen.getByRole('combobox', NUMBER)).toHaveValue('');
    expect(backend.call('placeCall')).not.toHaveBeenCalled();
  });

  it('keeps the link waiting while the sign-in screen is shown', async () => {
    native.take.mockResolvedValue(link('+15550142'));
    open(snapshotWith([], { session: 'needs-sign-in', accounts: [] }), '#/keypad');
    await Promise.resolve();
    expect(native.take).not.toHaveBeenCalled();
  });

  it('does not pull the user away from a call and shows the link when the keypad opens', async () => {
    native.take.mockResolvedValue(link('+15550142'));
    const backend = open(snapshotWith([talking('4')]), '#/call');
    await waitFor(() => {
      expect(native.take).toHaveBeenCalled();
    });
    await act(async () => {
      await new Promise((resolve) => {
        setTimeout(resolve, 20);
      });
    });
    expect(window.location.hash).toBe('#/call');
    expect(screen.getByRole('timer')).toBeInTheDocument();
    backend.show({ calls: [], focusedCallId: null });
    expect(await screen.findByRole('combobox', NUMBER)).toHaveValue('+15550142');
    expect(backend.call('placeCall')).not.toHaveBeenCalled();
  });

  it('drops a link the user left unused and does not bring it back after another call', async () => {
    native.take.mockResolvedValue(link('+15550142'));
    const backend = open(snapshotWith([]), '#/keypad');
    await waitFor(() => {
      expect(screen.getByRole('combobox', NUMBER)).toHaveValue('+15550142');
    });
    await act(async () => {
      window.location.hash = '#/recents';
      await new Promise((resolve) => {
        setTimeout(resolve, 0);
      });
    });
    backend.show({ calls: [talking('4')], focusedCallId: '4' });
    expect(await screen.findByRole('timer')).toBeInTheDocument();
    backend.show({ calls: [], focusedCallId: null });
    expect(await screen.findByRole('combobox', NUMBER)).toHaveValue('');
    expect(screen.queryByText('Number from a link')).not.toBeInTheDocument();
  });

  it('never reads links with the mock backend', async () => {
    native.take.mockResolvedValue(link('+15550142'));
    window.location.hash = '#/keypad';
    render(<App backend={new MockBackend('ready')} showDevTools={false} />);
    await act(async () => {
      await new Promise((resolve) => {
        setTimeout(resolve, 0);
      });
    });
    expect(native.take).not.toHaveBeenCalled();
    expect(native.hints).toHaveLength(0);
    expect(screen.getByRole('combobox', NUMBER)).toHaveValue('');
  });
});

describe('dialer rules', () => {
  it('keeps the call button off for an empty number', () => {
    open(snapshotWith([]), '#/keypad');
    expect(screen.getByRole('button', { name: 'Call' })).toBeDisabled();
  });

  it('keeps the call button off for an account that is not registered and says why', async () => {
    const accounts = baseSnapshot().accounts.map((account) => ({
      ...account,
      status: 'failed' as const,
    }));
    open(snapshotWith([], { accounts }), '#/keypad');
    await userEvent.setup().type(screen.getByRole('combobox', NUMBER), '5551234');
    const call = screen.getByRole('button', { name: 'Call' });
    expect(call).toBeDisabled();
    const reason = document.getElementById(call.getAttribute('aria-describedby') ?? '');
    expect(reason).toHaveTextContent("This account isn't registered");
  });

  it('says that there is no network and keeps the button off', () => {
    open(snapshotWith([], { network: 'offline' }), '#/keypad');
    expect(screen.getByRole('button', { name: 'Call' })).toBeDisabled();
    expect(screen.getAllByText('No network connection').length).toBeGreaterThan(0);
  });

  it('places one call on a double click and on a repeated Enter', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([]), '#/keypad');
    await user.type(screen.getByRole('combobox', NUMBER), '5551234');
    await user.dblClick(screen.getByRole('button', { name: 'Call' }));
    expect(backend.call('placeCall')).toHaveBeenCalledTimes(1);
    await user.type(screen.getByRole('combobox', NUMBER), '{Enter}{Enter}');
    expect(backend.call('placeCall')).toHaveBeenCalledTimes(1);
  });

  it('shows a number the core refuses under the field, not as a banner, and clears it on typing', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([]), '#/keypad');
    const field = screen.getByRole('combobox', NUMBER);
    await user.type(field, '12#');
    await user.click(screen.getByRole('button', { name: 'Call' }));
    backend.show({ error: { code: 'invalid-target', detail: null } });
    expect(screen.getByRole('alert')).toHaveTextContent("Hail can't dial that");
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(document.querySelector('.banner-title')).toBeNull();
    expect(screen.getByRole('button', { name: 'Call' })).toBeEnabled();
    await user.type(field, '4');
    expect(backend.call('dismissError')).toHaveBeenCalledTimes(1);
  });

  it('does not show a refusal that was already there when the keypad opened', () => {
    open(snapshotWith([], { error: { code: 'invalid-target', detail: null } }), '#/keypad');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows any other refusal in the error banner', () => {
    const backend = open(snapshotWith([]), '#/keypad');
    backend.show({ error: { code: 'command-failed', detail: 'unavailable' } });
    expect(screen.getByRole('alert')).toHaveTextContent("Calling isn't available right now");
  });
});
