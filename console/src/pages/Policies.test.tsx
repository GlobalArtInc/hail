import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

function row(code: string): HTMLElement {
  const element = screen.getByText(code, { selector: 'code' }).closest('.policy');
  if (!(element instanceof HTMLElement)) {
    throw new Error(`row ${code} not found`);
  }
  return element;
}

describe('policies', () => {
  it('shows the organisation layer with the honest enforcement notice', async () => {
    const { container } = renderRoute('/policies');
    expect(
      await screen.findByText('The app applies these settings; your PBX enforces'),
    ).toBeInTheDocument();
    await screen.findByText('srtp_required');
    expect(
      within(row('srtp_required')).getByRole('switch', { name: 'Lock: Require SRTP' }),
    ).toBeChecked();
    expect(within(row('offline_grace_days')).getByText('Default')).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('saves a changed value and a new lock on the organisation layer', async () => {
    const { user } = renderRoute('/policies');
    await screen.findByText('manual_accounts');
    const save = screen.getByRole('button', { name: 'Save changes' });
    expect(save).toBeDisabled();
    await user.selectOptions(within(row('manual_accounts')).getByRole('combobox'), "Don't allow");
    await user.click(
      within(row('manual_accounts')).getByRole('switch', { name: 'Lock: Personal SIP accounts' }),
    );
    expect(screen.getByText('You have unsaved changes.')).toBeInTheDocument();
    await user.click(save);
    expect(await screen.findByText('Policies saved.')).toBeInTheDocument();
  });

  it('offers view-only personal accounts with its help text and saves it', async () => {
    const { user } = renderRoute('/policies');
    await screen.findByText('manual_accounts');
    const control = within(row('manual_accounts')).getByRole('combobox');
    expect(within(row('manual_accounts')).queryByText(/can't add or edit/)).not.toBeInTheDocument();
    await user.selectOptions(control, 'Keep existing, no changes');
    expect(
      within(row('manual_accounts')).getByText(
        "Existing personal accounts stay listed and keep working. People can't add or edit them, only remove them.",
      ),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Policies saved.')).toBeInTheDocument();
    expect(control).toHaveValue('view_only');
  });

  it('rejects an invalid number and keeps Save disabled', async () => {
    const { user } = renderRoute('/policies');
    await screen.findByText('offline_grace_days');
    const input = within(row('offline_grace_days')).getByLabelText('Offline grace period');
    await user.clear(input);
    await user.type(input, '0');
    expect(
      within(row('offline_grace_days')).getByText('Enter a whole number, 1 or more.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  });

  it('shows inherited, overridden and locked rows on a group layer', async () => {
    renderRoute('/policies?layer=group&group=grp_sales');
    await screen.findByText('manual_accounts');
    expect(within(row('manual_accounts')).getByText('From Organisation')).toBeInTheDocument();
    expect(within(row('manual_accounts')).getByRole('combobox')).toBeDisabled();
    expect(within(row('offline_grace_days')).getByText('Set for Sales')).toBeInTheDocument();
    expect(
      within(row('srtp_required')).getByText("Locked by Organisation; can't be changed here"),
    ).toBeInTheDocument();
    expect(within(row('srtp_required')).getByText('Locked')).toBeInTheDocument();
    expect(
      within(row('srtp_required')).getByRole('switch', { name: 'Require SRTP' }),
    ).toBeDisabled();
  });

  it('overrides an inherited value and goes back to the inherited one', async () => {
    const { user } = renderRoute('/policies?layer=group&group=grp_sales');
    await screen.findByText('manual_accounts');
    await user.click(within(row('manual_accounts')).getByRole('button', { name: 'Override' }));
    expect(within(row('manual_accounts')).getByRole('combobox')).toBeEnabled();
    expect(within(row('manual_accounts')).getByText('Set for Sales')).toBeInTheDocument();
    await user.click(
      within(row('manual_accounts')).getByRole('button', { name: 'Use inherited value' }),
    );
    expect(within(row('manual_accounts')).getByText('From Organisation')).toBeInTheDocument();
  });

  it('shows what a user receives after the layers above', async () => {
    renderRoute('/policies?layer=user&user=usr_ana');
    await screen.findByText('max_accounts');
    expect(
      await screen.findByText(
        "Values below are what Ana Ribeiro's apps receive, after Organisation and Sales.",
      ),
    ).toBeInTheDocument();
    expect(within(row('max_accounts')).getByText('Set for Ana Ribeiro')).toBeInTheDocument();
    expect(within(row('offline_grace_days')).getByText('From Sales')).toBeInTheDocument();
  });

  it('shows the empty state for a group without overrides', async () => {
    const { user } = renderRoute('/policies?layer=group&group=grp_night');
    expect(await screen.findByText('No overrides for Night shift')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Add override' }));
    expect(await screen.findByText('manual_accounts')).toBeInTheDocument();
  });

  it('reorders codecs and saves them', async () => {
    const { user } = renderRoute('/policies');
    await screen.findByText('codecs.desktop.audio');
    const codecs = within(row('codecs.desktop.audio'));
    await user.click(codecs.getAllByRole('button', { name: 'Move down' })[0] as HTMLElement);
    const names = codecs.getAllByRole('listitem').map((item) => item.textContent);
    expect(names[0]).toContain('G.722');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Policies saved.')).toBeInTheDocument();
  });

  it('shows error and loading states', async () => {
    const error = renderRoute('/policies', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load policies")).toBeInTheDocument();
    error.unmount();
    renderRoute('/policies', { scenario: 'loading' });
    expect(await screen.findByText('Loading policies')).toBeInTheDocument();
  });
});
