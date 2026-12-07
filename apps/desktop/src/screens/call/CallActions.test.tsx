import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { open, other, snapshotWith, talking } from '../../test/callHarness';

vi.mock('../../backend/tauri/native', () => ({
  takeDialPrefill: () => Promise.resolve({ ok: true, prefill: null }),
  onDialPrefill: () => Promise.resolve(() => undefined),
}));

describe('call controls', () => {
  it('sends mute, hold and hang up for the focused call', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4'), other('5', { phase: 'held' })]), '#/call');
    await user.click(screen.getByRole('button', { name: 'Mute' }));
    await user.click(screen.getByRole('button', { name: 'Hold' }));
    await user.click(screen.getByRole('button', { name: 'End call' }));
    expect(backend.call('toggleMute')).toHaveBeenCalledExactlyOnceWith('4');
    expect(backend.call('toggleHold')).toHaveBeenCalledExactlyOnceWith('4');
    expect(backend.call('hangUp')).toHaveBeenCalledExactlyOnceWith('4');
  });

  it.each([
    ['End call', 'hangUp'],
    ['Mute', 'toggleMute'],
    ['Hold', 'toggleHold'],
  ] as const)('sends %s once on a double click', async (name, action) => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4')]), '#/call');
    await user.dblClick(screen.getByRole('button', { name }));
    expect(backend.call(action)).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name })).toBeDisabled();
  });

  it('enables the control again once the call state has moved on', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4')]), '#/call');
    await user.click(screen.getByRole('button', { name: 'Hold' }));
    expect(screen.getByRole('button', { name: 'Hold' })).toBeDisabled();
    backend.show({ calls: [talking('4', { phase: 'held' })] });
    expect(screen.getByRole('button', { name: 'Hold' })).toBeEnabled();
    await user.click(screen.getByRole('button', { name: 'Hold' }));
    expect(backend.call('toggleHold')).toHaveBeenCalledTimes(2);
  });

  it('enables the control again when the command was refused', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4')]), '#/call');
    await user.click(screen.getByRole('button', { name: 'Mute' }));
    expect(screen.getByRole('button', { name: 'Mute' })).toBeDisabled();
    backend.show({ error: { code: 'command-failed', detail: 'refused' } });
    expect(screen.getByRole('button', { name: 'Mute' })).toBeEnabled();
    expect(screen.getByRole('alert')).toHaveTextContent(
      "That can't be done in the call's current state.",
    );
  });

  it('offers adding a call on a free line only', () => {
    open(snapshotWith([talking('4')]), '#/call');
    expect(screen.getByRole('button', { name: 'Add call' })).toBeEnabled();
  });

  it('does not offer a third call', () => {
    open(snapshotWith([talking('4'), other('5', { phase: 'held' })]), '#/call');
    expect(screen.getByRole('button', { name: 'Add call' })).toBeDisabled();
  });
});

describe('in-call keypad', () => {
  async function openPad(calls = [talking('4')]) {
    const user = userEvent.setup();
    const backend = open(snapshotWith(calls), '#/call');
    await user.click(screen.getByRole('button', { name: 'Keypad' }));
    return { user, backend };
  }

  it('sends each key press with the call id', async () => {
    const { user, backend } = await openPad();
    const pad = screen.getByRole('group', { name: 'Keypad' });
    await user.click(within(pad).getByRole('button', { name: '5 JKL' }));
    await user.click(within(pad).getByRole('button', { name: '#' }));
    expect(backend.call('sendDtmf').mock.calls).toEqual([
      ['4', '5'],
      ['4', '#'],
    ]);
  });

  it('sends typed digits but not repeats, shortcuts or letters', async () => {
    const { backend } = await openPad();
    fireEvent.keyDown(window, { key: '7' });
    fireEvent.keyDown(window, { key: '8', repeat: true });
    fireEvent.keyDown(window, { key: '1', metaKey: true });
    fireEvent.keyDown(window, { key: 'x' });
    expect(backend.call('sendDtmf').mock.calls).toEqual([['4', '7']]);
  });

  it('sends nothing while the keypad is closed', () => {
    const backend = open(snapshotWith([talking('4')]), '#/call');
    fireEvent.keyDown(window, { key: '7' });
    expect(backend.call('sendDtmf')).not.toHaveBeenCalled();
  });

  it('sends nothing to a call that is not connected or is held', async () => {
    const { backend } = await openPad();
    backend.show({ calls: [talking('4', { phase: 'held' })] });
    fireEvent.keyDown(window, { key: '7' });
    const pad = screen.getByRole('group', { name: 'Keypad' });
    for (const key of within(pad).getAllByRole('button')) {
      expect(key).toBeDisabled();
    }
    backend.show({ calls: [talking('4', { phase: 'ringing' })] });
    fireEvent.keyDown(window, { key: '7' });
    expect(backend.call('sendDtmf')).not.toHaveBeenCalled();
  });

  it('shows what the core accepted', async () => {
    const { backend } = await openPad();
    backend.show({ calls: [talking('4', { dtmfSent: '12' })] });
    expect(screen.getByText('1 2')).toBeInTheDocument();
  });

  it('does not open the keypad on a call that is only ringing', () => {
    open(snapshotWith([talking('4', { phase: 'ringing' })]), '#/call');
    expect(screen.getByRole('button', { name: 'Keypad' })).toBeDisabled();
  });
});

describe('transfer requested by the far end', () => {
  const request = { id: '9', target: 'sip:204@pbx.example.org' };

  it('offers to accept or decline and sends the request id', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4', { transferRequest: request })]), '#/call');
    const bar = screen.getByRole('group', { name: 'Transfer request' });
    expect(bar).toHaveTextContent('Marcus Chen asks you to call 204');
    await user.click(within(bar).getByRole('button', { name: 'Accept' }));
    expect(backend.call('acceptTransferRequest')).toHaveBeenCalledExactlyOnceWith('9');
    expect(backend.call('rejectTransferRequest')).not.toHaveBeenCalled();
  });

  it('declines once even on a double click', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4', { transferRequest: request })]), '#/call');
    await user.dblClick(screen.getByRole('button', { name: 'Decline' }));
    expect(backend.call('rejectTransferRequest')).toHaveBeenCalledExactlyOnceWith('9');
  });

  it('shows no request when there is none', () => {
    open(snapshotWith([talking('4')]), '#/call');
    expect(screen.queryByRole('group', { name: 'Transfer request' })).not.toBeInTheDocument();
  });
});
