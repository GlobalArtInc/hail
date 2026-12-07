import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import type { AppSnapshot, AudioState, BackendKind } from '../../backend/types';
import { snapshotOf, stubBackend } from '../../test/stubBackend';
import type { StubBackend } from '../../test/stubBackend';

const RAW_KEY = /\b(app|error|common)\.[a-z][a-z0-9_.]+/;

function audioWith(overrides: Partial<AudioState>): AudioState {
  return { ...snapshotOf({}).audio, ...overrides };
}

function show(overrides: Partial<AppSnapshot>, kind: BackendKind = 'tauri'): StubBackend {
  window.location.hash = '#/settings/audio';
  const backend = stubBackend(overrides, kind);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('audio devices', () => {
  it('lists the system default and the current devices of each role', () => {
    show({});
    const mic = screen.getByLabelText('Microphone');
    expect(
      within(mic)
        .getAllByRole('option')
        .map((option) => option.textContent),
    ).toEqual(['System default', 'MacBook Pro Microphone', 'Evolve 65 Headset']);
    expect(mic).toHaveValue('default');
    expect(screen.getByLabelText('Speaker')).toHaveValue('out-evolve');
    expect(screen.getByLabelText('Ring on')).toHaveValue('out-macbook');
    expect(document.body.textContent).not.toMatch(RAW_KEY);
  });

  it('send the chosen device of the role, or the default', async () => {
    const user = userEvent.setup();
    const backend = show({});
    await user.selectOptions(screen.getByLabelText('Microphone'), 'in-evolve');
    await user.selectOptions(screen.getByLabelText('Speaker'), 'default');
    await user.selectOptions(screen.getByLabelText('Ring on'), 'out-evolve');
    expect(backend.calls('setAudioInput')).toEqual([['in-evolve']]);
    expect(backend.calls('setAudioOutput')).toEqual([['default']]);
    expect(backend.calls('setAudioRinger')).toEqual([['out-evolve']]);
  });

  it('never send a device that is not in the list', () => {
    const backend = show({});
    fireEvent.change(screen.getByLabelText('Microphone'), { target: { value: 'out-evolve' } });
    expect(backend.calls('setAudioInput')).toHaveLength(0);
    expect(backend.calls('setAudioOutput')).toHaveLength(0);
  });

  it('does not offer a device whose id is the reserved word', () => {
    show({
      audio: audioWith({
        inputs: [
          { id: 'default', name: 'Ghost' },
          { id: 'in-1', name: 'Mic' },
        ],
      }),
    });
    const options = within(screen.getByLabelText('Microphone')).getAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual(['System default', 'Mic']);
  });

  it('shows a chosen device that has left the list as unavailable', () => {
    show({ audio: audioWith({ inputChoice: 'in-gone', inputs: [] }) });
    const mic = screen.getByLabelText('Microphone');
    expect(mic).toHaveValue('in-gone');
    expect(within(mic).getByRole('option', { name: 'Unavailable device' })).toBeInTheDocument();
  });

  it('hides what stage 1 does not have, but not in the mock', () => {
    show({});
    expect(screen.queryByRole('meter')).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /tone|ringtone|Stop/ })).not.toBeInTheDocument();
  });
});

describe('audio screen states', () => {
  it('shows a loading state while the core starts', () => {
    show({ core: { status: 'starting', dataDirReady: false } });
    expect(screen.getByRole('status')).toHaveTextContent('Loading audio devices…');
    expect(screen.queryByLabelText('Microphone')).not.toBeInTheDocument();
  });

  it('shows an error state when the core failed', () => {
    show({ core: { status: 'failed', dataDirReady: false } });
    expect(screen.getByText("Audio devices aren't available")).toBeInTheDocument();
  });

  it('disables the choice when the engine reports no audio', () => {
    show({ audio: audioWith({ available: false, inputs: [], outputs: [] }) });
    expect(screen.getByRole('status')).toHaveTextContent("Audio isn't available");
    expect(screen.getByLabelText('Microphone')).toBeDisabled();
  });

  it('explains a denied microphone permission', () => {
    show({ audio: audioWith({ permission: 'denied' }) });
    expect(screen.getByRole('alert')).toHaveTextContent("Hail can't use the microphone");
  });
});

describe('audio screen in the mock', () => {
  it('keeps the level meter, the test buttons and the processing switches', () => {
    show({}, 'mock');
    expect(screen.getByRole('meter', { name: 'Input level' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play test tone' })).toBeInTheDocument();
    expect(screen.getAllByRole('checkbox')).toHaveLength(2);
  });
});
