import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createApi, expectNoViolations, renderRoute } from '../test/render';

describe('user card', () => {
  it('shows the profile, the accounts in app order, devices and activity', async () => {
    const { container } = renderRoute('/users/usr_ana');
    expect(
      await screen.findByRole('heading', { name: 'Ana Ribeiro', level: 1 }),
    ).toBeInTheDocument();
    const accounts = screen.getByRole('region', { name: 'SIP accounts' });
    const items = within(accounts).getAllByRole('listitem');
    expect(within(items[0] as HTMLElement).getByText('Sales line')).toBeInTheDocument();
    expect(
      within(items[1] as HTMLElement).getByText('Shared through group Sales'),
    ).toBeInTheDocument();
    expect(screen.getByText('MacBook Pro')).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('moves an account down and persists the order', async () => {
    const { user } = renderRoute('/users/usr_ana');
    const accounts = await screen.findByRole('region', { name: 'SIP accounts' });
    await user.click(
      within(accounts).getAllByRole('button', { name: 'Move down' })[0] as HTMLElement,
    );
    expect(await screen.findByText('Order saved.')).toBeInTheDocument();
    const items = await within(accounts).findAllByRole('listitem');
    expect(within(items[0] as HTMLElement).getByText('Sales queue')).toBeInTheDocument();
  });

  it('asks before disabling and states that a copied PBX password keeps working', async () => {
    const { user } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Disable user' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Disable Ana Ribeiro?' });
    expect(
      within(dialog).getByText(
        'A SIP password copied from a device keeps working on the PBX until you change it there.',
      ),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Disable user' }));
    expect(await screen.findByText('This user is disabled')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Enable user' }));
    expect(await screen.findByRole('button', { name: 'Disable user' })).toBeInTheDocument();
  });

  it('resets the password and shows the generated one only once', async () => {
    const { user } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    const reveal = await screen.findByRole('dialog', { name: 'New one-time password' });
    expect(within(reveal).getByLabelText<HTMLInputElement>('One-time password').value).toMatch(/-/);
    await user.click(within(reveal).getByRole('checkbox', { name: 'I have copied the password' }));
    await user.click(within(reveal).getByRole('button', { name: 'Done' }));
    expect(screen.queryByLabelText('One-time password')).not.toBeInTheDocument();
  });

  it('rejects a typed password that is too short', async () => {
    const { user } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(dialog).getByRole('radio', { name: 'Let me type a password' }));
    await user.type(within(dialog).getByLabelText('Password'), 'short');
    await user.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    expect(within(dialog).getByText('Use at least 12 characters.')).toBeInTheDocument();
  });

  it('explains why the signed-in administrator cannot disable themselves', async () => {
    const { user } = renderRoute('/users/usr_rui');
    await user.click(await screen.findByRole('button', { name: 'Disable user' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Disable user' }));
    expect(
      await within(dialog).findByText(
        "You can't disable your own account. Ask another administrator to do it.",
      ),
    ).toBeInTheDocument();
  });

  it('asks for the minimum length the password method sets', async () => {
    const prepared = createApi();
    const [method] = (await prepared.api.listAuthMethods()).items;
    if (method?.settings === null || method === undefined) {
      throw new Error('the seed has a password method');
    }
    await prepared.api.updateAuthMethod(
      method.id,
      { settings: { ...method.settings, min_length: 20 } },
      method.etag,
    );
    const { user } = renderRoute('/users/usr_ana', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(dialog).getByRole('radio', { name: 'Let me type a password' }));
    expect(await within(dialog).findByText(/^At least 20 characters/)).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText('Password'), 'fifteen-chars-1');
    await user.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    expect(within(dialog).getByText('Use at least 20 characters.')).toBeInTheDocument();
  });

  it('edits the profile', async () => {
    const { user } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit profile' });
    const name = within(dialog).getByLabelText('Display name');
    await user.clear(name);
    await user.type(name, 'Ana R. Ribeiro');
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(
      await screen.findByRole('heading', { name: 'Ana R. Ribeiro', level: 1 }),
    ).toBeInTheDocument();
  });

  it('asks before revoking a device', async () => {
    const { user } = renderRoute('/users/usr_ana');
    const devices = await screen.findByRole('region', { name: 'Devices' });
    await user.click(within(devices).getAllByRole('button', { name: 'Revoke' })[0] as HTMLElement);
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Revoke MacBook Pro of Ana Ribeiro?',
    });
    await user.click(within(dialog).getByRole('button', { name: 'Revoke device' }));
    expect(await screen.findByText(/MacBook Pro of Ana Ribeiro is revoked/)).toBeInTheDocument();
  });

  it('shows not-found, error and loading states', async () => {
    const missing = renderRoute('/users/usr_nobody');
    expect(await screen.findByText("This user doesn't exist")).toBeInTheDocument();
    missing.unmount();
    const failing = renderRoute('/users/usr_ana', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load this user")).toBeInTheDocument();
    failing.unmount();
    renderRoute('/users/usr_ana', { scenario: 'loading' });
    expect(await screen.findByText('Loading user')).toBeInTheDocument();
  });
});
