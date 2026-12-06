import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { problem } from '../api/errors';
import { createApi, renderRoute } from '../test/render';

const STALE = /Someone else changed this while you were editing/;

function row(code: string): HTMLElement {
  const element = screen.getByText(code, { selector: 'code' }).closest('.policy');
  if (!(element instanceof HTMLElement)) {
    throw new Error(`row ${code} not found`);
  }
  return element;
}

describe('stale-version reload on ETag edits', () => {
  it('reloads the policy layer and drops the stale draft', async () => {
    const prepared = createApi();
    const { user } = renderRoute('/policies', { prepared });
    await screen.findByText('manual_accounts');
    const layer = await prepared.api.getPolicy({ type: 'org' });
    await prepared.api.putPolicy(
      { type: 'org' },
      { settings: layer.settings, locked_keys: layer.locked_keys },
      layer.etag,
    );
    await user.selectOptions(within(row('manual_accounts')).getByRole('combobox'), "Don't allow");
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    const banner = await screen.findByRole('alert');
    expect(within(banner).getByText(STALE)).toBeInTheDocument();
    await user.click(within(banner).getByRole('button', { name: 'Reload' }));
    await waitFor(() => {
      expect(screen.queryByText(STALE)).not.toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  });

  it('reloads the user after a stale account order', async () => {
    const prepared = createApi();
    const { user } = renderRoute('/users/usr_ana', { prepared });
    const accounts = await screen.findByRole('region', { name: 'SIP accounts' });
    const current = await prepared.api.getUser('usr_ana');
    await prepared.api.updateUser('usr_ana', { display_name: 'Ana Elsewhere' }, current.etag);
    await user.click(
      within(accounts).getAllByRole('button', { name: 'Move down' })[0] as HTMLElement,
    );
    const banner = await screen.findByRole('alert');
    expect(within(banner).getByText(STALE)).toBeInTheDocument();
    await user.click(within(banner).getByRole('button', { name: 'Reload' }));
    expect(
      await screen.findByRole('heading', { name: 'Ana Elsewhere', level: 1 }),
    ).toBeInTheDocument();
    expect(screen.queryByText(STALE)).not.toBeInTheDocument();
  });

  it('offers the reload on a SIP server save', async () => {
    const prepared = createApi();
    prepared.api.updateSipServer = () => Promise.reject(problem(412, 'precondition_failed'));
    const reads = vi.spyOn(prepared.api, 'getSipServer');
    const { user } = renderRoute('/sip-servers/srv_main', { prepared });
    await screen.findByLabelText('SIP domain');
    const before = reads.mock.calls.length;
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    const banner = await screen.findByRole('alert');
    await user.click(within(banner).getByRole('button', { name: 'Reload' }));
    await waitFor(() => {
      expect(reads.mock.calls.length).toBeGreaterThan(before);
    });
  });

  it('offers the reload on the sign-in method settings', async () => {
    const prepared = createApi();
    prepared.api.updateAuthMethod = () => Promise.reject(problem(412, 'precondition_failed'));
    const reads = vi.spyOn(prepared.api, 'listAuthMethods');
    const { user } = renderRoute('/methods', { prepared });
    const form = await screen.findByRole('form', { name: 'Password settings' });
    const before = reads.mock.calls.length;
    await user.click(within(form).getByRole('button', { name: 'Save changes' }));
    await user.click(await within(form).findByRole('button', { name: 'Reload' }));
    await waitFor(() => {
      expect(reads.mock.calls.length).toBeGreaterThan(before);
    });
  });
});
