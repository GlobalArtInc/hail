import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { baseSnapshot } from '../../backend/mock/fixtures';
import { FakeBackend } from '../../test/fakeBackend';
import { open, other, snapshotWith, talking } from '../../test/callHarness';

vi.mock('../../backend/tauri/native', () => ({
  takeDialPrefill: () => Promise.resolve({ ok: true, prefill: null }),
  onDialPrefill: () => Promise.resolve(() => undefined),
}));

describe('call screen states', () => {
  it('shows an empty state with a way back to the keypad when no call is left', () => {
    open(snapshotWith([]), '#/call');
    expect(screen.getByRole('heading', { name: 'No active calls' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open keypad' })).toHaveAttribute('href', '#/keypad');
    expect(screen.queryByRole('timer')).not.toBeInTheDocument();
  });

  it('shows an outgoing call that is ringing without a timer and only what can be done', () => {
    open(snapshotWith([talking('4', { phase: 'ringing', elapsedSeconds: 0 })]), '#/call');
    expect(screen.getByRole('timer')).toHaveTextContent('Ringing…');
    expect(screen.getByRole('button', { name: 'Mute' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Keypad' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Hold' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Transfer' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Cancel call' })).toBeEnabled();
  });

  it('shows a talking call with the time from the connection, the line and the account', () => {
    open(snapshotWith([talking('4', { elapsedSeconds: 65 })]), '#/call');
    expect(screen.getByRole('timer')).toHaveTextContent('01:05');
    const card = screen.getByRole('button', { name: /Marcus Chen/ });
    expect(card).toHaveTextContent('Talking · 01:05');
    expect(card).toHaveTextContent('Line 1 · Sales line');
    expect(screen.getByRole('button', { name: 'Hold' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('shows a held call as pressed and says so on the card', () => {
    open(snapshotWith([talking('4', { phase: 'held', heldSeconds: 7 })]), '#/call');
    expect(screen.getByRole('button', { name: 'Hold' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: /Marcus Chen/ })).toHaveTextContent(
      'On hold · 00:07',
    );
  });

  it('keeps hold off while the engine has not confirmed it yet', () => {
    open(snapshotWith([talking('4', { phase: 'held', holdPending: true })]), '#/call');
    expect(screen.getByRole('button', { name: 'Hold' })).toBeDisabled();
    expect(screen.getByRole('button', { name: /Marcus Chen/ })).toHaveTextContent(
      'Putting on hold…',
    );
  });

  it('tells that the other side put the call on hold', () => {
    open(snapshotWith([talking('4', { remoteHold: true })]), '#/call');
    expect(screen.getByRole('button', { name: /Marcus Chen/ })).toHaveTextContent(
      'They put you on hold',
    );
  });

  it('shows an ending call and does not offer to end it again', () => {
    open(snapshotWith([talking('4', { ending: true })]), '#/call');
    expect(screen.getByRole('button', { name: /Marcus Chen/ })).toHaveTextContent('Ending…');
    expect(screen.getByRole('button', { name: 'End call' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Mute' })).toBeDisabled();
  });

  it('lists two calls as cards and moves only the focus when a card is chosen', async () => {
    const user = userEvent.setup();
    const backend = open(
      snapshotWith([talking('4'), other('5', { phase: 'held', heldSeconds: 63 })]),
      '#/call',
    );
    const cards = screen.getAllByRole('button', { name: /Chen|Nair/ });
    expect(cards).toHaveLength(2);
    expect(cards[0]).toHaveAttribute('aria-current', 'true');
    await user.click(cards[1] ?? cards[0]!);
    expect(backend.call('focusCall')).toHaveBeenCalledExactlyOnceWith('5');
    expect(backend.call('toggleHold')).not.toHaveBeenCalled();
  });

  it('shows the consultation leg of an attended transfer and completes only once it is connected', async () => {
    const user = userEvent.setup();
    const original = talking('4', {
      phase: 'consult-waiting',
      transfer: { kind: 'consulting', stage: null },
    });
    const leg = other('5', { phase: 'ringing', elapsedSeconds: 0 });
    const backend = open(
      snapshotWith([original, leg], {
        focusedCallId: '5',
        transfer: { originalCallId: '4', consultCallId: '5' },
      }),
      '#/call',
    );
    const bar = screen.getByRole('group', { name: 'Transfer with consultation' });
    expect(bar).toHaveTextContent('Calling Priya Nair before the transfer…');
    expect(within(bar).getByRole('button', { name: 'Complete transfer' })).toBeDisabled();
    expect(screen.getByRole('button', { name: /Marcus Chen/ })).toHaveTextContent(
      'On hold · waiting for transfer',
    );
    await user.click(within(bar).getByRole('button', { name: 'Cancel transfer' }));
    expect(backend.call('cancelTransfer')).toHaveBeenCalledTimes(1);
    backend.show({ calls: [original, { ...leg, phase: 'talking' }] });
    expect(within(bar).getByRole('button', { name: 'Complete transfer' })).toBeEnabled();
    expect(bar).toHaveTextContent('Talking to Priya Nair before the transfer');
  });

  it.each([
    ['requested', 'Asking the other side to transfer…'],
    ['trying', 'Connecting to the transfer target…'],
    ['ringing', 'The transfer target is ringing…'],
    ['succeeded', 'Transferred'],
  ] as const)(
    'shows the %s stage of a blind transfer and keeps the call from other changes',
    (stage, text) => {
      open(snapshotWith([talking('4', { transfer: { kind: 'blind', stage } })]), '#/call');
      expect(screen.getAllByText(text).length).toBeGreaterThan(0);
      expect(screen.getByRole('button', { name: 'Transfer' })).toBeDisabled();
      expect(screen.getByRole('button', { name: 'Hold' })).toBeDisabled();
    },
  );

  it('shows the quality only when the core reported one', () => {
    open(snapshotWith([talking('4', { quality: null })]), '#/call');
    expect(screen.queryByText(/^Quality:/)).not.toBeInTheDocument();
  });

  it('shows a Do Not Disturb indicator in the header while it is on', () => {
    const backend = open(snapshotWith([talking('4')]), '#/call');
    expect(screen.queryByText('Do Not Disturb is on')).not.toBeInTheDocument();
    backend.show({ settings: { ...baseSnapshot().settings, doNotDisturb: true } });
    expect(screen.getByText('Do Not Disturb is on')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Do Not Disturb' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
  });

  it('turns Do Not Disturb on and off with the opposite of what is shown', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([talking('4')]), '#/call');
    await user.click(screen.getByRole('button', { name: 'Do Not Disturb' }));
    expect(backend.call('setDoNotDisturb')).toHaveBeenCalledExactlyOnceWith(true);
  });

  it('keeps the screen working when the focused call is replaced', () => {
    const backend = new FakeBackend(snapshotWith([talking('4')]));
    window.location.hash = '#/call';
    render(<App backend={backend} showDevTools={false} />);
    act(() => {
      backend.show(snapshotWith([other('5')]));
    });
    expect(screen.getByRole('heading', { name: 'Priya Nair' })).toBeInTheDocument();
  });
});
