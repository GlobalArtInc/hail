import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_SOUND_PREFERENCES, setSoundPreferences } from '../audio/preferences';
import { MAX_KEY_TONES } from '../audio/tones';
import { openToned } from '../test/fakeTones';
import { open, snapshotWith, talking } from '../test/callHarness';

vi.mock('../backend/tauri/native', () => ({
  takeDialPrefill: () => Promise.resolve({ ok: true, prefill: null }),
  onDialPrefill: () => Promise.resolve(() => undefined),
}));

const FIVE = [[770, 1336]];

describe('key tones on the dialer', () => {
  it('play one tone for a pressed on-screen key', async () => {
    const user = userEvent.setup();
    const { tones } = openToned(snapshotWith([]), '#/keypad');
    const pad = screen.getByRole('group', { name: 'Keypad' });
    await user.click(within(pad).getByRole('button', { name: '5 JKL' }));
    expect(tones.frequencies).toEqual(FIVE);
    expect(screen.getByRole('combobox', { name: 'Number or name' })).toHaveValue('5');
  });

  it('play a tone for every typed digit, star and hash, one per press', async () => {
    const user = userEvent.setup();
    const { tones } = openToned(snapshotWith([]), '#/keypad');
    await user.click(screen.getByRole('combobox', { name: 'Number or name' }));
    await user.keyboard('5*#0');
    expect(tones.frequencies).toEqual([
      [770, 1336],
      [941, 1209],
      [941, 1477],
      [941, 1336],
    ]);
  });

  it('stay silent for letters, a space, Enter, shortcuts, repeats and pasted text', async () => {
    const user = userEvent.setup();
    const { tones } = openToned(snapshotWith([]), '#/keypad');
    const field = screen.getByRole('combobox', { name: 'Number or name' });
    await user.click(field);
    await user.keyboard('ab D{Enter}');
    fireEvent.keyDown(field, { key: '5', repeat: true });
    fireEvent.keyDown(field, { key: '5', metaKey: true });
    fireEvent.keyDown(field, { key: '5', ctrlKey: true });
    await user.paste('12345');
    expect(tones.voices).toHaveLength(0);
  });

  it('keep at most four tones sounding when keys come fast', async () => {
    const user = userEvent.setup();
    const { tones } = openToned(snapshotWith([]), '#/keypad');
    await user.click(screen.getByRole('combobox', { name: 'Number or name' }));
    for (let press = 0; press < 3; press += 1) {
      await user.keyboard('123');
    }
    expect(tones.voices).toHaveLength(9);
    expect(tones.sounding.length).toBeLessThanOrEqual(MAX_KEY_TONES);
  });

  it('are silent when the setting is off, from the screen and the keyboard', async () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, keyTones: false });
    const user = userEvent.setup();
    const { tones } = openToned(snapshotWith([]), '#/keypad');
    await user.click(
      within(screen.getByRole('group', { name: 'Keypad' })).getByRole('button', { name: '5 JKL' }),
    );
    await user.click(screen.getByRole('combobox', { name: 'Number or name' }));
    await user.keyboard('55');
    expect(tones.voices).toHaveLength(0);
    expect(screen.getByRole('combobox', { name: 'Number or name' })).toHaveValue('555');
  });

  it('leave the dialer working where there is no audio at all', async () => {
    const user = userEvent.setup();
    open(snapshotWith([]), '#/keypad');
    await user.click(
      within(screen.getByRole('group', { name: 'Keypad' })).getByRole('button', { name: '2 ABC' }),
    );
    expect(screen.getByRole('combobox', { name: 'Number or name' })).toHaveValue('2');
  });
});

describe('key tones in a call', () => {
  async function openPad() {
    const user = userEvent.setup();
    const opened = openToned(snapshotWith([talking('4')]), '#/call');
    await user.click(screen.getByRole('button', { name: 'Keypad' }));
    return { user, ...opened };
  }

  it('play a tone beside sending the digit to the line', async () => {
    const { user, backend, tones } = await openPad();
    const pad = screen.getByRole('group', { name: 'Keypad' });
    await user.click(within(pad).getByRole('button', { name: '5 JKL' }));
    expect(tones.frequencies).toEqual(FIVE);
    expect(backend.call('sendDtmf').mock.calls).toEqual([['4', '5']]);
  });

  it('play a tone for a typed digit but not for a repeat or a letter', async () => {
    const { backend, tones } = await openPad();
    fireEvent.keyDown(window, { key: '5' });
    fireEvent.keyDown(window, { key: '5', repeat: true });
    fireEvent.keyDown(window, { key: 'x' });
    expect(tones.frequencies).toEqual(FIVE);
    expect(backend.call('sendDtmf').mock.calls).toEqual([['4', '5']]);
  });

  it('still send the digit when the setting is off', async () => {
    setSoundPreferences({ ...DEFAULT_SOUND_PREFERENCES, keyTones: false });
    const { user, backend, tones } = await openPad();
    await user.click(
      within(screen.getByRole('group', { name: 'Keypad' })).getByRole('button', { name: '5 JKL' }),
    );
    expect(tones.voices).toHaveLength(0);
    expect(backend.call('sendDtmf').mock.calls).toEqual([['4', '5']]);
  });
});

describe('the incoming call window', () => {
  it('plays nothing and does not wake the audio output', () => {
    const outgoing = talking('4', { phase: 'ringing', signalling: 'ringing' });
    const { tones } = openToned(snapshotWith([outgoing]), '#/incoming');
    fireEvent.pointerDown(window);
    expect(tones.voices).toHaveLength(0);
    expect(tones.prepared).toBe(0);
  });
});
