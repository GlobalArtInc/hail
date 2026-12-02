import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { problem } from '../api/errors';
import { createApi, expectNoViolations, renderRoute } from '../test/render';

describe('SIP accounts', () => {
  it('lists accounts and filters the unassigned ones', async () => {
    const { user, container } = renderRoute('/accounts/acc_queue');
    const table = await screen.findByRole('table', { name: 'SIP accounts' });
    expect(within(table).getAllByRole('row')).toHaveLength(15);
    expect(screen.getByText('14 accounts')).toBeInTheDocument();
    await expectNoViolations(container);
    await user.click(screen.getByRole('checkbox', { name: 'Unassigned only' }));
    expect(await screen.findByText('2 accounts')).toBeInTheDocument();
  });

  it('never shows a stored password: only its state', async () => {
    renderRoute('/accounts/acc_queue');
    const panel = await screen.findByRole('region', { name: 'Sales queue' });
    expect(within(panel).getByText(/^Stored · changed/)).toBeInTheDocument();
    expect(within(panel).queryByLabelText('New password')).not.toBeInTheDocument();
    expect(panel.querySelectorAll('input[type="password"]')).toHaveLength(0);
  });

  it('replaces the password through a write-only field and saves', async () => {
    const { user } = renderRoute('/accounts/acc_queue');
    const panel = await screen.findByRole('region', { name: 'Sales queue' });
    await user.click(within(panel).getByRole('button', { name: 'Replace' }));
    const field = within(panel).getByLabelText('New password');
    expect(field).toHaveAttribute('type', 'password');
    await user.type(field, 'S3cret-value-1');
    expect(within(panel).getByText(/Passwords are write-only/)).toBeInTheDocument();
    expect(field.getAttribute('value')).toBeNull();
    expect(document.body.innerHTML).not.toContain('S3cret-value-1');
    await user.click(within(panel).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Changes saved')).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('S3cret-value-1');
    expect(document.body.innerHTML).not.toContain('S3cret-value-1');
  });

  it('requires a new password when replacing', async () => {
    const { user } = renderRoute('/accounts/acc_queue');
    const panel = await screen.findByRole('region', { name: 'Sales queue' });
    await user.click(within(panel).getByRole('button', { name: 'Replace' }));
    await user.click(within(panel).getByRole('button', { name: 'Save changes' }));
    expect(await within(panel).findByText('Set a password for this account.')).toBeInTheDocument();
  });

  it('creates an account and validates the address', async () => {
    const { user } = renderRoute('/accounts/new');
    const panel = await screen.findByRole('region', { name: 'New SIP account' });
    await user.type(within(panel).getByLabelText('SIP address'), 'bad address');
    await user.type(within(panel).getByLabelText('Name in the app'), 'Spare line');
    await user.type(within(panel).getByLabelText('New password'), 'p4ss-word-123');
    await user.click(within(panel).getByRole('button', { name: 'Add SIP account' }));
    expect(
      await within(panel).findByText('Use letters, digits and . _ - + only, without a domain.'),
    ).toBeInTheDocument();
    const address = within(panel).getByLabelText('SIP address');
    await user.clear(address);
    await user.type(address, '2999');
    expect(within(panel).getByLabelText('Auth username')).toHaveValue('2999');
    await user.click(within(panel).getByRole('button', { name: 'Add SIP account' }));
    expect(await screen.findByText('SIP account added.')).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'Spare line' })).toBeInTheDocument();
  });

  it('assigns a user and removes the assignment', async () => {
    const { user } = renderRoute('/accounts/acc_lisbon');
    const panel = await screen.findByRole('region', { name: 'Lisbon reception' });
    await user.click(within(panel).getByRole('button', { name: 'Assign' }));
    const dialog = await screen.findByRole('dialog', { name: 'Assign Lisbon reception' });
    await user.selectOptions(await within(dialog).findByLabelText('Choose…'), 'Elena Petrova');
    await user.click(within(dialog).getByRole('button', { name: 'Assign' }));
    expect(await screen.findByText('Account assigned.')).toBeInTheDocument();
    const refreshed = await screen.findByRole('region', { name: 'Lisbon reception' });
    await user.click(
      await within(refreshed).findByRole('button', { name: 'Unassign Elena Petrova' }),
    );
    expect(await screen.findByText('Assignment removed.')).toBeInTheDocument();
  });

  it('changes the position of an assignment', async () => {
    const { user } = renderRoute('/accounts/acc_queue');
    const panel = await screen.findByRole('region', { name: 'Sales queue' });
    const position = within(panel).getByLabelText('Position in the app for Sales');
    await user.clear(position);
    await user.type(position, '5');
    await user.click(within(panel).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Changes saved')).toBeInTheDocument();
    expect(
      await within(await screen.findByRole('region', { name: 'Sales queue' })).findByLabelText(
        'Position in the app for Sales',
      ),
    ).toHaveValue('5');
  });

  it('keeps the saved account when the position step fails and retries only that step', async () => {
    const prepared = createApi();
    const update = vi.spyOn(prepared.api, 'updateSipAccount');
    const reorder = vi
      .spyOn(prepared.api, 'updateAssignment')
      .mockRejectedValueOnce(problem(503, 'service_unavailable'));
    const { user } = renderRoute('/accounts/acc_queue', { prepared });
    const panel = await screen.findByRole('region', { name: 'Sales queue' });
    const name = within(panel).getByLabelText('Name in the app');
    await user.clear(name);
    await user.type(name, 'Sales desk');
    const position = within(panel).getByLabelText('Position in the app for Sales');
    await user.clear(position);
    await user.type(position, '5');
    await user.click(within(panel).getByRole('button', { name: 'Save changes' }));
    expect(await within(panel).findByText(/service_unavailable/)).toBeInTheDocument();
    expect(within(panel).getByLabelText('Position in the app for Sales')).toHaveValue('5');
    await user.click(within(panel).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Changes saved')).toBeInTheDocument();
    expect(update).toHaveBeenCalledTimes(1);
    expect(reorder).toHaveBeenCalledTimes(2);
    const saved = await prepared.api.getSipAccount('acc_queue');
    expect(saved.display_name).toBe('Sales desk');
    expect(saved.assignments.find((item) => item.assignee.name === 'Sales')?.position).toBe(5);
  });

  it('deletes an account after confirmation', async () => {
    const { user } = renderRoute('/accounts/acc_fax');
    const panel = await screen.findByRole('region', { name: 'Fax gateway test' });
    expect(within(panel).getByText('Not set')).toBeInTheDocument();
    await user.click(within(panel).getByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Delete Fax gateway test?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete SIP account' }));
    expect(await screen.findByText('SIP account deleted.')).toBeInTheDocument();
  });

  it('shows empty, error and loading states', async () => {
    const empty = renderRoute('/accounts', { scenario: 'empty' });
    expect(await screen.findByText('No SIP accounts yet')).toBeInTheDocument();
    empty.unmount();
    const error = renderRoute('/accounts', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load SIP accounts")).toBeInTheDocument();
    error.unmount();
    renderRoute('/accounts', { scenario: 'loading' });
    expect(await screen.findByText('Loading SIP accounts')).toBeInTheDocument();
  });
});
