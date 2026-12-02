import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { SipServerFields } from '../api/contract';
import { createApi, expectNoViolations, renderRoute } from '../test/render';

const NEW_SERVER: SipServerFields = {
  label: 'Spare PBX',
  domain: 'spare.example.com',
  port: null,
  registrar: null,
  outbound_proxy: null,
  register: true,
  register_expires: 3600,
  transport: 'tls',
  srtp: 'required',
  allow_self_signed: false,
  ca_pins: [],
  rport: true,
  keepalive: null,
  nat: { mode: 'none', urls: [] },
  dtmf: 'rfc2833',
  voicemail_number: null,
  credential_mode: 'static',
};

describe('SIP servers list', () => {
  it('lists servers and flags unencrypted transport', async () => {
    const { container } = renderRoute('/sip-servers');
    const table = await screen.findByRole('table', { name: 'SIP servers' });
    expect(within(table).getAllByRole('row')).toHaveLength(4);
    expect(within(table).getByText('UDP, unencrypted')).toBeInTheDocument();
    expect(within(table).getByText('branch-pbx.example.com:5061')).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('shows empty, error and loading states', async () => {
    const empty = renderRoute('/sip-servers', { scenario: 'empty' });
    expect(await screen.findByText('No SIP servers yet')).toBeInTheDocument();
    empty.unmount();
    const error = renderRoute('/sip-servers', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load SIP servers")).toBeInTheDocument();
    error.unmount();
    renderRoute('/sip-servers', { scenario: 'loading' });
    expect(await screen.findByText('Loading SIP servers')).toBeInTheDocument();
  });
});

describe('SIP server form', () => {
  it('has six sections with a hint under fields and no secrets', async () => {
    const { container } = renderRoute('/sip-servers/srv_main');
    expect(await screen.findByRole('heading', { name: 'Main PBX', level: 1 })).toBeInTheDocument();
    for (const name of [
      'General',
      'Registration and proxy',
      'Transport and encryption',
      'NAT and keep-alive',
      'Calls',
      'Credentials',
    ]) {
      expect(screen.getByRole('heading', { name, level: 2 })).toBeInTheDocument();
    }
    const domain = screen.getByLabelText('SIP domain');
    expect(domain).toHaveAccessibleDescription(/The domain in account addresses/);
    expect(screen.getByRole('button', { name: 'Delete SIP server' })).toBeDisabled();
    expect(screen.getByText('Move or delete its 10 accounts first.')).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('lists the invalid fields, links to them and saves once fixed', async () => {
    const { user } = renderRoute('/sip-servers/srv_main');
    const domain = await screen.findByLabelText('SIP domain');
    await user.clear(domain);
    await user.type(domain, 'https://pbx.example.com');
    await user.clear(screen.getByLabelText('Pin 1'));
    await user.type(screen.getByLabelText('Pin 1'), 'sha256:abc');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    const banner = await screen.findByRole('alert');
    expect(within(banner).getByText('Fix 2 fields before saving')).toBeInTheDocument();
    expect(domain).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('Enter a host name without https:// or a path.')).toBeInTheDocument();
    expect(screen.getByText('A pin is sha256: and 44 base64 characters.')).toBeInTheDocument();
    await user.click(within(banner).getByRole('link', { name: 'SIP domain' }));
    expect(domain).toHaveFocus();
    await user.clear(domain);
    await user.type(domain, 'pbx2.example.com');
    await user.click(screen.getByRole('button', { name: 'Remove pin' }));
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('SIP server saved.')).toBeInTheDocument();
    expect(await screen.findByRole('table', { name: 'SIP servers' })).toBeInTheDocument();
    expect(screen.getByText('pbx2.example.com')).toBeInTheDocument();
  });

  it('shows a save failure banner with the code and request id', async () => {
    const { user, state } = renderRoute('/sip-servers/srv_main');
    await screen.findByLabelText('SIP domain');
    state.scenario = 'save_error';
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    const banner = await screen.findByRole('alert');
    expect(within(banner).getByText('Changes were not saved')).toBeInTheDocument();
    expect(within(banner).getByText(/Error conflict · request 01JDZ4M2Q8/)).toBeInTheDocument();
  });

  it('creates a server from the empty form', async () => {
    const { user } = renderRoute('/sip-servers/new');
    expect(
      await screen.findByRole('heading', { name: 'Add SIP server', level: 1 }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Add SIP server' }));
    expect(await screen.findByText('Fix 2 fields before saving')).toBeInTheDocument();
    await user.type(screen.getByLabelText('Label'), 'Spare PBX');
    await user.type(screen.getByLabelText('SIP domain'), 'spare.example.com');
    await user.click(screen.getByRole('button', { name: 'Add SIP server' }));
    expect(await screen.findByText('SIP server added.')).toBeInTheDocument();
    expect(await screen.findByText('spare.example.com')).toBeInTheDocument();
  });

  it('requires a STUN URL when STUN is chosen and warns about self-signed certificates', async () => {
    const { user } = renderRoute('/sip-servers/new');
    await screen.findByRole('heading', { name: 'Add SIP server', level: 1 });
    await user.click(screen.getByRole('radio', { name: 'STUN' }));
    await user.type(screen.getByLabelText('Label'), 'X');
    await user.type(screen.getByLabelText('SIP domain'), 'x.example.com');
    await user.click(screen.getByRole('button', { name: 'Add SIP server' }));
    expect(await screen.findByText('Enter at least one STUN URL.')).toBeInTheDocument();
    expect(screen.getByLabelText('Accept self-signed certificates')).toHaveAccessibleDescription(
      /including an attacker's/,
    );
  });

  it('deletes a server that has no accounts after confirmation', async () => {
    const prepared = createApi();
    const created = await prepared.api.createSipServer(NEW_SERVER, 'key-new-server');
    const { user } = renderRoute(`/sip-servers/${created.id}`, { prepared });
    await user.click(await screen.findByRole('button', { name: 'Delete SIP server' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Delete Spare PBX?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete SIP server' }));
    expect(await screen.findByText('SIP server deleted.')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByText('spare.example.com')).not.toBeInTheDocument();
    });
  });

  it('shows an error state for an unknown server', async () => {
    renderRoute('/sip-servers/srv_missing');
    expect(await screen.findByText("Couldn't load SIP servers")).toBeInTheDocument();
  });
});

describe('credential mode', () => {
  it('offers only static credentials in stage 1 and shows the later modes disabled', async () => {
    renderRoute('/sip-servers/srv_main');
    const group = await screen.findByRole('group', { name: 'Credential mode for new accounts' });
    expect(within(group).getByRole('radio', { name: /^Static password/ })).toBeChecked();
    expect(within(group).getByRole('radio', { name: /^Edge credentials/ })).toBeDisabled();
    expect(within(group).getByRole('radio', { name: /^Short-lived credentials/ })).toBeDisabled();
  });
});

describe('unsaved changes', () => {
  it('asks before leaving an edited form and stays when told to', async () => {
    const { user, router } = renderRoute('/sip-servers/srv_main');
    const label = await screen.findByLabelText('Label');
    await user.type(label, ' edited');
    const nav = screen.getByRole('navigation', { name: 'Main navigation' });
    await user.click(within(nav).getByRole('link', { name: 'Users' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Leave without saving?' });
    await user.click(within(dialog).getByRole('button', { name: 'Stay on this page' }));
    expect(router.state.location.pathname).toBe('/sip-servers/srv_main');
    expect(screen.getByLabelText('Label')).toHaveValue('Main PBX edited');
    await user.click(within(nav).getByRole('link', { name: 'Users' }));
    await user.click(await screen.findByRole('button', { name: 'Leave without saving' }));
    expect(await screen.findByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
  });
});
