import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import { LAB_LINE, SALES_LINE } from '../../backend/mock/fixtures';
import type { Account, AppSnapshot } from '../../backend/types';
import { manualAccount, stubBackend } from '../../test/stubBackend';
import type { StubBackend } from '../../test/stubBackend';

const ANA = manualAccount('m1', 'Personal', { username: 'ana', domain: 'sip.example.org' });
const RAW_KEY = /\b(app|error|common)\.[a-z][a-z0-9_.]+/;

function show(overrides: Partial<AppSnapshot>): StubBackend {
  window.location.hash = '#/settings/accounts';
  const backend = stubBackend(overrides);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

function onlyCall(backend: StubBackend, name: Parameters<StubBackend['calls']>[0]) {
  const calls = backend.calls(name);
  expect(calls).toHaveLength(1);
  return calls[0] ?? [];
}

describe('provisioned accounts', () => {
  it('are shown locked: no inputs, no save, no removal, no unreleased controls', () => {
    show({ accounts: [SALES_LINE] });
    expect(screen.getByText('Managed by your organisation')).toBeInTheDocument();
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove account' })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    expect(document.body.textContent).not.toMatch(RAW_KEY);
  });

  it('name the reason of a failed registration in the list', () => {
    show({
      accounts: [
        {
          ...SALES_LINE,
          status: 'failed',
          registrationFailure: { reason: 'limit', status: 403, text: '403 Maximum Registrations' },
        },
      ],
    });
    expect(screen.getAllByText('Device limit reached').length).toBeGreaterThan(0);
    expect(screen.getByRole('alert')).toHaveTextContent('Server reply: 403 Maximum Registrations');
  });

  it('show a failed registration with a retry that asks the core to retry', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [{ ...SALES_LINE, status: 'failed' }] });
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('Registration failed');
    await user.click(within(alert).getByRole('button', { name: 'Try again' }));
    expect(backend.calls('retryRegistration')).toHaveLength(1);
  });
});

describe('manual accounts', () => {
  it('keep the stored password when the password field is left empty', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    expect(screen.getByLabelText('SIP address')).toHaveValue('ana@sip.example.org');
    expect(screen.getByLabelText('Password')).toHaveValue('');
    await user.clear(screen.getByLabelText(/^Name/));
    await user.type(screen.getByLabelText(/^Name/), 'Home');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const [id, draft] = onlyCall(backend, 'updatePersonalAccount');
    expect(id).toBe('m1');
    expect(draft).toMatchObject({
      label: 'Home',
      username: 'ana',
      domain: 'sip.example.org',
      password: '',
    });
  });

  it('send a new password once and leave nothing of it in the form afterwards', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    await user.type(screen.getByLabelText('Password'), 'tr0ub4dor');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(onlyCall(backend, 'updatePersonalAccount')[1]).toMatchObject({ password: 'tr0ub4dor' });
    expect(screen.getByLabelText('Password')).toHaveValue('');
    expect(document.body.innerHTML).not.toContain('tr0ub4dor');
  });

  it('ask for the password again when the server or the port changes', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    const address = screen.getByLabelText('SIP address');
    await user.clear(address);
    await user.type(address, 'ana@other.example.org');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByLabelText('Password')).toHaveAccessibleDescription(
      /Enter the password again/,
    );
    expect(backend.calls('updatePersonalAccount')).toHaveLength(0);
    await user.type(screen.getByLabelText('Password'), 'x1');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(onlyCall(backend, 'updatePersonalAccount')[1]).toMatchObject({
      domain: 'other.example.org',
      password: 'x1',
    });
  });

  it('ask for the password again when only the port changes', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    await user.type(screen.getByLabelText(/^Port/), '5061');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(backend.calls('updatePersonalAccount')).toHaveLength(0);
    expect(screen.getByLabelText('Password')).toHaveAttribute('aria-invalid', 'true');
  });

  it('refuse a port outside 1 to 65535 without calling the core', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    await user.type(screen.getByLabelText(/^Port/), '70000');
    await user.type(screen.getByLabelText('Password'), 'x1');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(backend.calls('updatePersonalAccount')).toHaveLength(0);
    expect(screen.getByLabelText(/^Port/)).toHaveAttribute('aria-invalid', 'true');
  });

  it('are removed by id', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [ANA] });
    await user.click(screen.getAllByRole('button', { name: 'Remove account' })[0]!);
    expect(onlyCall(backend, 'removeAccount')).toEqual(['m1']);
  });

  it('keep two accounts with the same id apart by their origin', async () => {
    const user = userEvent.setup();
    const twin: Account = manualAccount(SALES_LINE.id, 'Twin');
    show({ accounts: [SALES_LINE, twin] });
    await user.click(screen.getByRole('link', { name: /Twin/ }));
    expect(screen.getByLabelText('SIP address')).toHaveValue('ana@sip.example.org');
    await user.click(screen.getByRole('link', { name: /Sales line/ }));
    expect(screen.queryByLabelText('SIP address')).not.toBeInTheDocument();
  });
});

describe('adding a manual account', () => {
  it('sends the typed account with its password, then closes the form', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [] });
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByLabelText('SIP address'), 'lab@sip.example.net');
    await user.type(within(dialog).getByLabelText('Password'), 's3cret');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(onlyCall(backend, 'addPersonalAccount')[0]).toEqual({
      label: null,
      displayName: null,
      username: 'lab',
      authUser: null,
      domain: 'sip.example.net',
      port: null,
      transport: 'tls',
      encryption: 'required',
      password: 's3cret',
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(document.body.innerHTML).not.toContain('s3cret');
  });

  it('sends the server, transport and encryption chosen under the details', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [] });
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByLabelText('SIP address'), 'lab@sip.example.net');
    await user.type(within(dialog).getByLabelText('Password'), 'pw');
    await user.click(within(dialog).getByText('Server, transport and encryption'));
    await user.type(within(dialog).getByLabelText(/^Port/), '5070');
    await user.selectOptions(within(dialog).getByLabelText('Transport'), 'tcp');
    await user.selectOptions(within(dialog).getByLabelText('Encryption'), 'optional');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(onlyCall(backend, 'addPersonalAccount')[0]).toMatchObject({
      port: 5070,
      transport: 'tcp',
      encryption: 'optional',
    });
  });

  it('needs an address and a password before anything is sent', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [] });
    await user.click(screen.getByRole('button', { name: 'Add personal account' }));
    const dialog = screen.getByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Add and register' }));
    expect(within(dialog).getAllByRole('alert')).toHaveLength(2);
    expect(backend.calls('addPersonalAccount')).toHaveLength(0);
  });
});

describe('the personal accounts policy', () => {
  it('hides manual accounts that look registered and disables adding when denied', () => {
    show({
      accounts: [SALES_LINE, ANA, LAB_LINE],
      settings: {
        personalAccountsAllowed: false,
        personalAccountsViewOnly: false,
        doNotDisturb: false,
      },
    });
    expect(screen.queryByText('Personal')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('SIP address')).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Lab line/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add personal account' })).toBeDisabled();
    expect(screen.getByText('Personal accounts are off')).toBeInTheDocument();
  });

  describe('view only', () => {
    const VIEW_ONLY = {
      personalAccountsAllowed: true,
      personalAccountsViewOnly: true,
      doNotDisturb: false,
    };

    it('lists the personal account read-only and disables adding with the reason', async () => {
      const user = userEvent.setup();
      show({ accounts: [SALES_LINE, ANA], settings: VIEW_ONLY });
      await user.click(screen.getByRole('link', { name: /Personal/ }));
      expect(screen.getByLabelText('SIP address')).toBeDisabled();
      expect(screen.getByLabelText(/^Name/)).toBeDisabled();
      expect(screen.getByLabelText('Password')).toBeDisabled();
      expect(screen.getByLabelText('Transport')).toBeDisabled();
      expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Add personal account' })).toHaveAttribute(
        'aria-disabled',
        'true',
      );
      expect(
        screen.getByText("Your organisation doesn't allow adding personal accounts."),
      ).toHaveAttribute('role', 'tooltip');
      expect(screen.queryByText('Personal accounts are off')).not.toBeInTheDocument();
    });

    it('still removes the personal account and leaves the managed one locked', async () => {
      const user = userEvent.setup();
      const backend = show({ accounts: [SALES_LINE, ANA], settings: VIEW_ONLY });
      await user.click(screen.getByRole('link', { name: /Personal/ }));
      await user.click(screen.getAllByRole('button', { name: 'Remove account' })[0]!);
      expect(onlyCall(backend, 'removeAccount')).toEqual(['m1']);
      await user.click(screen.getByRole('link', { name: /Sales line/ }));
      expect(screen.getByText('Managed by your organisation')).toBeInTheDocument();
    });
  });

  it('hides a manual account the core reports as off by policy', () => {
    show({ accounts: [SALES_LINE, { ...ANA, label: '', status: 'off-by-policy', manual: null }] });
    const list = screen.getByRole('navigation', { name: 'Accounts' });
    expect(within(list).getAllByRole('link')).toHaveLength(1);
    expect(screen.getByText('Personal accounts are off')).toBeInTheDocument();
  });
});

describe('account screen states', () => {
  it('says there are no accounts yet', () => {
    show({ accounts: [] });
    expect(screen.getByText('No accounts yet')).toBeInTheDocument();
  });

  it('shows a loading state while the core starts', () => {
    show({ core: { status: 'starting', dataDirReady: false }, accounts: [] });
    expect(screen.getByRole('status')).toHaveTextContent('Loading accounts…');
    expect(screen.queryByText('No accounts yet')).not.toBeInTheDocument();
  });

  it('shows an error state when the core failed', () => {
    show({ core: { status: 'failed', dataDirReady: false }, accounts: [] });
    expect(screen.getByText("Accounts aren't available")).toBeInTheDocument();
  });

  it('says accounts wait for the network while offline', () => {
    show({ accounts: [SALES_LINE], network: 'offline' });
    expect(screen.getByRole('status')).toHaveTextContent('No network connection');
  });

  it.each([
    ['invalid-account', "That account can't be added"],
    ['personal-accounts-off', 'Personal accounts are turned off'],
  ] as const)('shows the core refusal %s', (code, title) => {
    show({ accounts: [ANA], error: { code, detail: null } });
    expect(screen.getByRole('alert')).toHaveTextContent(title);
  });

  it('offers sign-in without a server and sign-out with one', () => {
    show({ accounts: [ANA], session: 'personal-only' });
    expect(screen.getByRole('button', { name: 'Sign in…' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign out…' })).not.toBeInTheDocument();
  });

  it('can sign out of a session whose user is not known to the screen', async () => {
    const user = userEvent.setup();
    const backend = show({ accounts: [SALES_LINE], session: 'signed-in' });
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    expect(backend.calls('signOut')).toHaveLength(1);
  });
});
