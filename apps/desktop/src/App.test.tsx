import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from './App';
import { MockBackend } from './backend/mock/MockBackend';

function renderApp(scenario: string, hash: string, showDevTools = false) {
  window.location.hash = hash;
  const backend = new MockBackend(scenario);
  render(<App backend={backend} showDevTools={showDevTools} />);
  return backend;
}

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

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('dialer', () => {
  it('lists directory matches for typed digits and places the call, then shows the call screen', async () => {
    const user = userEvent.setup();
    const backend = renderApp('ready', '#/keypad');
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '2002');
    const options = within(screen.getByRole('listbox', { name: 'Matches' })).getAllByRole('option');
    expect(options).toHaveLength(1);
    expect(options[0]).toHaveTextContent('Priya Nair');
    await user.click(screen.getByRole('button', { name: 'Call' }));
    expect(backend.getSnapshot().calls[0]?.party.name).toBe('Priya Nair');
    expect(await screen.findByRole('timer')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Priya Nair' })).toBeInTheDocument();
  });

  it('keeps the call button disabled and explains the state while offline', () => {
    renderApp('offline', '#/keypad');
    expect(screen.getByRole('button', { name: 'Call' })).toBeDisabled();
    expect(screen.getByRole('status')).toHaveTextContent('No network connection');
  });

  it('shows the registration failure with a retry that clears it', async () => {
    const user = userEvent.setup();
    const backend = renderApp('failed', '#/keypad');
    expect(screen.getByText("Sales line can't register")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(backend.getSnapshot().accounts.every((account) => account.status === 'registered')).toBe(
      true,
    );
  });

  it('uses the compact layout with bottom tabs when the window is narrow', () => {
    setCompact(true);
    renderApp('ready', '#/keypad');
    expect(screen.getAllByRole('navigation', { name: 'Sections' })).toHaveLength(1);
    expect(screen.getByText('3 accounts registered')).toBeInTheDocument();
  });
});

describe('global shortcuts', () => {
  it('stops listening once the app unmounts', () => {
    window.location.hash = '#/keypad';
    const backend = new MockBackend('ready');
    const { unmount } = render(<App backend={backend} showDevTools={false} />);
    fireEvent.keyDown(window, { key: '2', metaKey: true });
    expect(window.location.hash).toBe('#/favourites');
    unmount();
    fireEvent.keyDown(window, { key: '3', metaKey: true });
    expect(window.location.hash).toBe('#/favourites');
  });

  it('does not navigate while a sheet is open', async () => {
    const user = userEvent.setup();
    renderApp('ready', '#/settings/accounts');
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    fireEvent.keyDown(window, { key: '3', metaKey: true });
    expect(window.location.hash).toBe('#/settings/accounts');
  });
});

describe('status region', () => {
  it('exists before a status appears so the change is announced', () => {
    const backend = renderApp('ready', '#/keypad');
    const region = screen.getByRole('status');
    expect(region).toBeEmptyDOMElement();
    act(() => {
      backend.dev.applyScenario('offline');
    });
    expect(screen.getByRole('status')).toBe(region);
    expect(region).toHaveTextContent('No network connection');
  });
});

describe('compact layout', () => {
  it('keeps the directory search and Do Not Disturb reachable', async () => {
    const user = userEvent.setup();
    setCompact(true);
    const backend = renderApp('ready', '#/directory');
    await user.type(
      screen.getByRole('searchbox', { name: 'Search people and numbers' }),
      'priya n',
    );
    const listbox = await screen.findByRole('listbox', { name: 'Directory' });
    expect(within(listbox).getAllByRole('option')).toHaveLength(1);
    const dnd = screen.getByRole('button', { name: 'Do Not Disturb' });
    await user.click(dnd);
    expect(backend.getSnapshot().settings.doNotDisturb).toBe(true);
    expect(dnd).toHaveAttribute('aria-pressed', 'true');
  });
});

describe('call screen', () => {
  it('toggles mute and hold with pressed state and ends the call', async () => {
    const user = userEvent.setup();
    const backend = renderApp('call', '#/call');
    const mute = screen.getByRole('button', { name: 'Mute' });
    await user.click(mute);
    expect(mute).toHaveAttribute('aria-pressed', 'true');
    await user.click(screen.getByRole('button', { name: 'Hold' }));
    expect(screen.getByRole('button', { name: 'Hold' })).toHaveAttribute('aria-pressed', 'true');
    await user.click(screen.getByRole('button', { name: 'End call' }));
    expect(backend.getSnapshot().calls).toHaveLength(0);
    expect(await screen.findByRole('combobox', { name: 'Number or name' })).toBeInTheDocument();
  });

  it('opens the transfer sheet and starts a talk-first transfer', async () => {
    const user = userEvent.setup();
    const backend = renderApp('call', '#/call');
    await user.click(screen.getByRole('button', { name: 'Transfer' }));
    const sheet = screen.getByRole('dialog', { name: 'Transfer Marcus Chen' });
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), 'priya n');
    await user.click(within(sheet).getByRole('button', { name: 'Talk first' }));
    expect(backend.getSnapshot().transfer).not.toBeNull();
    expect(await screen.findByRole('button', { name: 'Complete transfer' })).toBeInTheDocument();
  });

  it('warns when the call is not encrypted', () => {
    renderApp('call-insecure', '#/call');
    expect(screen.getByText("This call isn't encrypted")).toBeInTheDocument();
    expect(screen.getByText('Quality: Fair')).toBeInTheDocument();
  });

  it('shows no quality indicator while no quality is reported', () => {
    renderApp('call-unrated', '#/call');
    expect(screen.getByText('Encrypted')).toBeInTheDocument();
    expect(screen.queryByText(/^Quality:/)).not.toBeInTheDocument();
  });

  it('sends DTMF digits from the in-call keypad', async () => {
    const user = userEvent.setup();
    const backend = renderApp('call', '#/call');
    await user.click(screen.getByRole('button', { name: 'Keypad' }));
    const pad = screen.getByRole('group', { name: 'Keypad' });
    await user.click(within(pad).getByRole('button', { name: '5 JKL' }));
    expect(backend.getSnapshot().calls[0]?.dtmfSent).toBe('5');
    fireEvent.keyDown(window, { key: '7', repeat: true });
    expect(backend.getSnapshot().calls[0]?.dtmfSent).toBe('5');
    fireEvent.keyDown(window, { key: '7' });
    expect(backend.getSnapshot().calls[0]?.dtmfSent).toBe('57');
  });
});

describe('incoming call', () => {
  it('offers hold-and-answer during a call and answers on click', async () => {
    const user = userEvent.setup();
    const backend = renderApp('incoming-waiting', '#/incoming');
    await user.click(screen.getByRole('button', { name: 'Hold and answer' }));
    expect(backend.getSnapshot().calls).toHaveLength(2);
  });

  it('does not grab keyboard focus when it appears', () => {
    renderApp('incoming', '#/incoming');
    expect(screen.getByRole('alertdialog')).toBeInTheDocument();
    expect(document.body).toHaveFocus();
  });
});

describe('sign-in', () => {
  it('shows the first-run screen with the server prompt and signs in', async () => {
    const user = userEvent.setup();
    const backend = renderApp('first-run', '#/signin');
    expect(
      screen.getByRole('heading', { name: 'Sign in to your organisation' }),
    ).toBeInTheDocument();
    const continueButton = screen.getByRole('button', { name: 'Continue' });
    expect(continueButton).toBeDisabled();
    await user.type(screen.getByLabelText('Server address or work e-mail'), 'ana@example.com');
    await user.click(continueButton);
    expect(backend.getSnapshot().signIn.step).toBe('resolving');
    expect(await screen.findByText('Hail account')).toBeInTheDocument();
    expect(screen.getByText('hail.example.com')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Hail account/ }));
    await user.type(screen.getByLabelText('Username'), 'ana');
    await user.type(screen.getByLabelText('Password'), 'wrong');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(await screen.findByText('Wrong username or password.')).toBeInTheDocument();
    expect(screen.getByLabelText('Password')).toHaveAttribute('aria-invalid', 'true');
  });

  it('shows the server domain on the untrusted certificate step', () => {
    const backend = new MockBackend('first-run');
    backend.dev.jumpToSignInStep('tls');
    window.location.hash = '#/signin';
    render(<App backend={backend} showDevTools={false} />);
    expect(screen.getByRole('alert')).toHaveTextContent("Can't verify hail.example.com");
    expect(screen.getByText('hail.example.com', { selector: '.mono' })).toBeInTheDocument();
  });
});

describe('secondary screens', () => {
  it('shows the managed account as locked with only ringing editable', () => {
    renderApp('ready', '#/settings/accounts');
    expect(screen.getByText('Managed by Example Corp')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Ring for this account' })).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: 'SIP address' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove account' })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
  });

  it('validates the personal account address before adding', async () => {
    const user = userEvent.setup();
    const backend = renderApp('ready', '#/settings/accounts');
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByLabelText('SIP address'), 'ana@sip');
    await user.type(within(dialog).getByLabelText('Password'), 'secret');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(within(dialog).getByRole('alert')).toHaveTextContent('Use the form name@domain');
    expect(backend.getSnapshot().accounts).toHaveLength(3);
    await user.clear(within(dialog).getByLabelText('SIP address'));
    await user.type(within(dialog).getByLabelText('SIP address'), 'ana@sip.example.net');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(backend.getSnapshot().accounts).toHaveLength(4);
  });

  it('flags an empty password instead of ignoring the submit', async () => {
    const user = userEvent.setup();
    const backend = renderApp('ready', '#/settings/accounts');
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByLabelText('SIP address'), 'ana@sip.example.net');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(within(dialog).getByLabelText('Password')).toHaveAttribute('aria-invalid', 'true');
    expect(within(dialog).getByRole('alert')).toHaveTextContent('Enter the account password.');
    expect(backend.getSnapshot().accounts).toHaveLength(3);
  });

  it('explains the denied microphone permission', () => {
    renderApp('audio-denied', '#/settings/audio');
    expect(screen.getByRole('alert')).toHaveTextContent("Hail can't use the microphone");
    expect(screen.getByRole('meter', { name: 'Input level' })).toHaveAttribute(
      'aria-valuenow',
      '0',
    );
  });

  it('shows poor-network diagnostics with a warning', () => {
    renderApp('diag-poor', '#/diagnostics');
    expect(screen.getByText('Audio may break up')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Packet loss and jitter/ })).toBeInTheDocument();
  });

  it('shows the idle diagnostics state without a call', () => {
    renderApp('ready', '#/diagnostics');
    expect(screen.getByText('No call in progress')).toBeInTheDocument();
    expect(screen.getByText('Sales line')).toBeInTheDocument();
  });

  it('shows an empty directory error with a retry that asks again', async () => {
    const user = userEvent.setup();
    const backend = renderApp('directory-error', '#/directory');
    const search = vi.spyOn(backend, 'searchDirectory');
    await user.type(screen.getByRole('searchbox', { name: 'Search people and numbers' }), 'pr');
    const title = { name: "The directory can't be reached" };
    expect(await screen.findByRole('heading', title)).toBeInTheDocument();
    expect(search).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => {
      expect(search).toHaveBeenCalledTimes(2);
    });
    expect(search).toHaveBeenLastCalledWith({ text: 'pr', cursor: null, limit: null });
    expect(await screen.findByRole('heading', title)).toBeInTheDocument();
  });

  it('filters recents to missed calls and confirms before clearing history', async () => {
    const user = userEvent.setup();
    const backend = renderApp('ready', '#/recents');
    await user.click(await screen.findByRole('radio', { name: 'Missed' }));
    expect(screen.queryByText('Priya Nair')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Clear history…' }));
    expect(backend.getSnapshot().history.length).toBeGreaterThan(0);
    await user.click(screen.getByRole('button', { name: 'Clear history' }));
    expect(backend.getSnapshot().history).toHaveLength(0);
    expect(await screen.findByText('No calls yet')).toBeInTheDocument();
  });
});

describe('development tools', () => {
  it('hides the panel unless enabled', () => {
    renderApp('ready', '#/keypad', false);
    expect(screen.queryByText('Development controls')).not.toBeInTheDocument();
  });

  it('switches scenarios and the explicit theme', async () => {
    const user = userEvent.setup();
    renderApp('ready', '#/keypad', true);
    await user.click(await screen.findByText('Development controls'));
    await user.click(screen.getByRole('button', { name: 'Dark' }));
    expect(document.documentElement).toHaveAttribute('data-theme', 'dark');
    await user.click(screen.getByRole('button', { name: 'System' }));
    expect(document.documentElement).not.toHaveAttribute('data-theme');
    await user.click(screen.getByRole('button', { name: 'No network' }));
    expect(screen.getByRole('status')).toHaveTextContent('No network connection');
  });

  it('shows the development banner when the server reports dev mode', () => {
    const backend = renderApp('ready', '#/keypad');
    act(() => {
      backend.dev.setDevMode(true);
    });
    expect(
      screen.getByText("Development server. Don't use it for real calls."),
    ).toBeInTheDocument();
  });

  it('draws the menu bar preview from the registration state', async () => {
    renderApp('offline', '#/dev/menubar');
    expect(await screen.findByText('Menu bar item preview')).toBeInTheDocument();
    expect(screen.getAllByText('No network connection').length).toBeGreaterThan(0);
  });
});
