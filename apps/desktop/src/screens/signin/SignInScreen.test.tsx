import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { fireEvent } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import type { SignInMethod, SignInState } from '../../backend/types';
import { FakeBackend, signInSnapshot } from '../../test/fakeBackend';

const METHODS: readonly SignInMethod[] = [
  { id: 'password', label: 'Company password', kind: 'challenge' },
  { id: 'sso', label: 'Work SSO', kind: 'browser' },
  { id: 'smartcard', label: 'Smart card', kind: 'unsupported' },
];

const FOUND: Partial<SignInState> = {
  address: 'ana@corp.example',
  domain: 'hail.corp.example',
  organisation: 'Corp',
  methods: METHODS,
};

function renderSignIn(signIn: Partial<SignInState>): FakeBackend {
  const backend = new FakeBackend(signInSnapshot(signIn));
  window.location.hash = '#/signin';
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('server domain on every sign-in screen', () => {
  const screens: readonly (readonly [string, Partial<SignInState>])[] = [
    ['resolving', { step: 'resolving', address: 'ana@corp.example', domain: 'corp.example' }],
    ['notfound', { step: 'notfound', address: 'ana@corp.example', domain: 'corp.example' }],
    ['tls', { ...FOUND, step: 'tls' }],
    ['offline', { ...FOUND, step: 'offline' }],
    ['unavailable', { ...FOUND, step: 'offline', failure: 'unavailable' }],
    ['update', { ...FOUND, step: 'update', requiredVersion: '9.0.0' }],
    ['methods', { ...FOUND, step: 'methods' }],
    ['newer', { ...FOUND, step: 'newer' }],
    [
      'challenge',
      {
        ...FOUND,
        step: 'challenge',
        challenge: {
          stepId: 'credentials',
          intro: null,
          fields: [{ name: 'user', label: 'User', kind: 'text', required: true, options: null }],
        },
      },
    ],
    ['browser', { ...FOUND, step: 'browser' }],
    ['provisioning', { ...FOUND, step: 'provisioning', provisioningDone: 1 }],
  ];

  it.each(screens)('names the domain of the signIn state on the %s screen', (_name, signIn) => {
    renderSignIn(signIn);
    const chip = screen.getByRole('group', { name: 'You are signing in to this server' });
    expect(chip).toHaveTextContent(signIn.domain ?? 'missing');
  });

  it('shows no chip before a domain is known', () => {
    renderSignIn({ step: 'address' });
    expect(screen.queryByRole('group', { name: 'You are signing in to this server' })).toBeNull();
  });

  it('never takes the domain from text that the server supplied', () => {
    renderSignIn({
      ...FOUND,
      step: 'methods',
      organisation: 'evil.example',
      methods: [{ id: 'p', label: 'Sign in at evil.example', kind: 'challenge' }],
    });
    const chip = screen.getByRole('group', { name: 'You are signing in to this server' });
    expect(chip).toHaveTextContent('hail.corp.example');
    expect(chip).not.toHaveTextContent('evil.example');
  });
});

describe('address step', () => {
  it('sends the typed address once and disables the button while the core is busy', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ step: 'address' });
    const button = screen.getByRole('button', { name: 'Continue' });
    expect(button).toBeDisabled();
    await user.type(screen.getByLabelText('Server address or work e-mail'), 'ana@corp.example');
    await user.click(button);
    expect(backend.call('submitAddress')).toHaveBeenCalledExactlyOnceWith('ana@corp.example');
    backend.show(signInSnapshot({ step: 'address', busy: true, address: 'ana@corp.example' }));
    expect(screen.getByRole('button', { name: 'Continue' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    fireEvent.submit(screen.getByLabelText('Server address or work e-mail').closest('form')!);
    expect(backend.call('submitAddress')).toHaveBeenCalledTimes(1);
  });

  it('keeps the cancel button of a lookup usable and sends restart', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({
      step: 'resolving',
      address: 'ana@corp.example',
      domain: 'corp.example',
      busy: true,
    });
    expect(screen.getByRole('button', { name: 'Looking up corp.example…' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(backend.call('signInRestart')).toHaveBeenCalledOnce();
  });

  it('shows the missing server with the domain that was typed', () => {
    renderSignIn({ step: 'notfound', address: 'ana@corp.example', domain: 'corp.example' });
    expect(screen.getByRole('alert')).toHaveTextContent('No Hail server found for corp.example.');
  });

  it.each([
    ['rejected', 'The server turned down this sign-in'],
    ['timed-out', 'Sign-in took too long'],
  ] as const)('shows %s as its own message and not as a missing server', (failure, title) => {
    renderSignIn({ step: 'address', address: 'x', failure });
    expect(screen.getByRole('alert')).toHaveTextContent(title);
    expect(screen.queryByText(/No Hail server found/)).toBeNull();
  });

  it('lets the user continue without a server', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ step: 'address' });
    await user.click(screen.getByRole('button', { name: 'Use without a server' }));
    expect(backend.call('continueWithoutServer')).toHaveBeenCalledOnce();
  });
});

describe('failure screens', () => {
  it('offers a retry on the certificate screen with the address that failed', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ ...FOUND, step: 'tls', address: 'ana@corp.example' });
    expect(screen.getByRole('alert')).toHaveTextContent("Can't verify hail.corp.example");
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(backend.call('submitAddress')).toHaveBeenCalledWith('ana@corp.example');
  });

  it('tells a server that does not answer from a missing network', () => {
    renderSignIn({ ...FOUND, step: 'offline', failure: 'unavailable' });
    expect(screen.getByRole('alert')).toHaveTextContent("hail.corp.example isn't answering");
    expect(screen.queryByText('No network connection')).toBeNull();
  });

  it.each(['offline', 'unavailable'] as const)(
    'turns the retry off on the %s screen while the core is busy',
    async (failure) => {
      const user = userEvent.setup();
      const backend = renderSignIn({ ...FOUND, step: 'offline', failure, busy: true });
      const retry = screen.getByRole('button', { name: 'Try again' });
      expect(retry).toBeDisabled();
      await user.click(retry);
      expect(backend.call('submitAddress')).not.toHaveBeenCalled();
    },
  );

  it('names the missing network when offline', () => {
    renderSignIn({ ...FOUND, step: 'offline', failure: 'offline' });
    expect(screen.getByRole('alert')).toHaveTextContent('No network connection');
  });

  it('states the version the server asks for', () => {
    renderSignIn({ ...FOUND, step: 'update', requiredVersion: '9.0.0' });
    expect(screen.getByRole('alert')).toHaveTextContent('9.0.0');
  });
});

describe('method picker', () => {
  it('lists the methods of the server and starts the chosen one', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ ...FOUND, step: 'methods' });
    const list = screen.getByRole('list');
    expect(within(list).getAllByRole('button')).toHaveLength(3);
    expect(within(list).getByRole('button', { name: /Smart card/ })).toBeDisabled();
    await user.click(within(list).getByRole('button', { name: /Work SSO/ }));
    expect(backend.call('chooseSignInMethod')).toHaveBeenCalledExactlyOnceWith('sso');
    await user.click(screen.getByRole('button', { name: 'Use a different server' }));
    expect(backend.call('signInRestart')).toHaveBeenCalledOnce();
  });

  it('disables every method while a step runs', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ ...FOUND, step: 'methods', busy: true });
    const buttons = within(screen.getByRole('list')).getAllByRole('button');
    expect(buttons.every((button) => button instanceof HTMLButtonElement && button.disabled)).toBe(
      true,
    );
    await user.click(buttons[0]!);
    expect(backend.call('chooseSignInMethod')).not.toHaveBeenCalled();
  });

  it.each([
    ['unavailable', 'Hail could'],
    ['rejected', 'The server turned down'],
    ['timed-out', 'Sign-in took too long'],
    ['needs-update', 'This sign-in step needs a newer Hail'],
    ['offline', 'No network connection'],
    ['tls', "Can't verify hail.corp.example"],
  ] as const)('keeps the methods and shows the %s failure', (failure, text) => {
    renderSignIn({ ...FOUND, step: 'methods', failure });
    expect(screen.getByRole('alert')).toHaveTextContent(text);
    expect(within(screen.getByRole('list')).getAllByRole('button')).toHaveLength(3);
  });
});

describe('browser wait', () => {
  it('names the domain, offers only cancel and sends back', async () => {
    const user = userEvent.setup();
    const backend = renderSignIn({ ...FOUND, step: 'browser', busy: true });
    expect(screen.getByText(/We opened hail.corp.example in your browser/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /again/ })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(backend.call('signInBack')).toHaveBeenCalledOnce();
  });
});

describe('provisioning', () => {
  it('shows the accounts received and offers no way back', () => {
    renderSignIn({
      ...FOUND,
      step: 'provisioning',
      provisioningDone: 2,
      acceptedAccounts: 3,
      methods: [],
    });
    expect(screen.getByText('Signed in')).toBeInTheDocument();
    expect(screen.getByText('Received 3 accounts')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('names one account in the singular', () => {
    renderSignIn({ ...FOUND, step: 'provisioning', provisioningDone: 2, acceptedAccounts: 1 });
    expect(screen.getByText('Received 1 account')).toBeInTheDocument();
  });

  it('shows no account line before any account arrived', () => {
    renderSignIn({ ...FOUND, step: 'provisioning', provisioningDone: 1, acceptedAccounts: 0 });
    expect(screen.getByText('Signed in')).toBeInTheDocument();
    expect(screen.queryByText(/^Received/)).toBeNull();
  });
});

describe('text', () => {
  const steps: readonly SignInState['step'][] = [
    'address',
    'resolving',
    'notfound',
    'tls',
    'offline',
    'update',
    'methods',
    'newer',
    'browser',
    'provisioning',
  ];

  it.each(steps)('shows no raw translation key on the %s screen', (step) => {
    renderSignIn({ ...FOUND, step, failure: step === 'offline' ? 'unavailable' : null });
    expect(document.body.textContent).not.toMatch(/\bapp\.[a-z_]+\.[a-z_.]+/);
  });
});
