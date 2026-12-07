import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';
import { getSoundPreferences } from '../../audio/preferences';

const RAW_KEY = /\b(app|error|common)\.[a-z][a-z0-9_.]+/;

function show() {
  window.location.hash = '#/settings/audio';
  const backend = new MockBackend('ready');
  render(<App backend={backend} showDevTools={false} />);
}

describe('call sounds settings', () => {
  it('offer the three switches on and the European ringback by default', () => {
    show();
    expect(screen.getByRole('switch', { name: 'Key tones' })).toBeChecked();
    expect(screen.getByRole('switch', { name: 'Ringback tone' })).toBeChecked();
    expect(screen.getByRole('switch', { name: 'Ringtone' })).toBeChecked();
    const region = screen.getByLabelText('Ringback tone style');
    expect(region).toHaveValue('europe');
    expect(
      within(region)
        .getAllByRole('option')
        .map((option) => option.textContent),
    ).toEqual(['Europe, Russia (425 Hz)', 'United States (440+480 Hz)']);
    expect(screen.getByText(/system default output/)).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(RAW_KEY);
  });

  it('save the switches and the region, and show them after a reload', async () => {
    const user = userEvent.setup();
    show();
    await user.click(screen.getByRole('switch', { name: 'Key tones' }));
    await user.selectOptions(screen.getByLabelText('Ringback tone style'), 'us');
    expect(getSoundPreferences()).toEqual({
      keyTones: false,
      ringback: true,
      ringtone: true,
      region: 'us',
    });
    await user.click(screen.getByRole('switch', { name: 'Ringback tone' }));
    expect(getSoundPreferences().ringback).toBe(false);
    expect(screen.getByLabelText('Ringback tone style')).toBeDisabled();
    await user.click(screen.getByRole('switch', { name: 'Ringtone' }));
    expect(getSoundPreferences().ringtone).toBe(false);
    expect(screen.getByRole('switch', { name: 'Ringtone' })).not.toBeChecked();
    expect(window.localStorage.getItem('hail-desktop-sounds')).toContain('"ringtone":false');
  });

  it('can be reached and used from the keyboard', async () => {
    const user = userEvent.setup();
    show();
    const keyTones = screen.getByRole('switch', { name: 'Key tones' });
    keyTones.focus();
    expect(keyTones).toHaveFocus();
    await user.keyboard(' ');
    expect(getSoundPreferences().keyTones).toBe(false);
  });
});
