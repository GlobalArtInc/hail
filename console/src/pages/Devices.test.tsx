import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

describe('devices', () => {
  it('lists active devices and can show revoked ones', async () => {
    const { user, container } = renderRoute('/devices');
    const table = await screen.findByRole('table', { name: 'Devices' });
    expect(within(table).getAllByRole('row')).toHaveLength(6);
    expect(screen.getByText('5 devices')).toBeInTheDocument();
    await expectNoViolations(container);
    await user.selectOptions(screen.getByRole('combobox', { name: 'Status' }), 'All devices');
    expect(await screen.findByText('6 devices')).toBeInTheDocument();
    expect(screen.getByText('by Rui Costa, 14 Nov')).toBeInTheDocument();
  });

  it('filters by system and searches by user', async () => {
    const { user } = renderRoute('/devices');
    await screen.findByRole('table', { name: 'Devices' });
    await user.selectOptions(screen.getByRole('combobox', { name: 'System' }), 'Linux');
    expect(await screen.findByText('1 device')).toBeInTheDocument();
    await user.selectOptions(screen.getByRole('combobox', { name: 'System' }), 'Any system');
    await user.type(screen.getByRole('searchbox', { name: 'Search by user or device' }), 'priya');
    expect(await screen.findByText('2 devices')).toBeInTheDocument();
  });

  it('asks before revoking and says that a copied PBX password keeps working', async () => {
    const { user } = renderRoute('/devices');
    const table = await screen.findByRole('table', { name: 'Devices' });
    await user.click(within(table).getAllByRole('button', { name: 'Revoke' })[0] as HTMLElement);
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Revoke MacBook Pro of Ana Ribeiro?',
    });
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    expect(
      within(dialog).getByText('A call in progress continues until it ends.'),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        'A SIP password copied from a device keeps working on the PBX until you change it there.',
      ),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Revoke device' }));
    expect(
      await screen.findByText(
        'MacBook Pro of Ana Ribeiro is revoked. The app signs out within seconds.',
      ),
    ).toBeInTheDocument();
    expect(await screen.findByText('4 devices')).toBeInTheDocument();
  });

  it('cancels a revocation without changing anything', async () => {
    const { user } = renderRoute('/devices');
    const table = await screen.findByRole('table', { name: 'Devices' });
    await user.click(within(table).getAllByRole('button', { name: 'Revoke' })[0] as HTMLElement);
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Cancel' }),
    );
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(screen.getByText('5 devices')).toBeInTheDocument();
  });

  it('shows empty, error and loading states', async () => {
    const empty = renderRoute('/devices', { scenario: 'empty' });
    expect(await screen.findByText('No devices yet')).toBeInTheDocument();
    empty.unmount();
    const error = renderRoute('/devices', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load devices")).toBeInTheDocument();
    error.unmount();
    renderRoute('/devices', { scenario: 'loading' });
    expect(await screen.findByText('Loading devices')).toBeInTheDocument();
  });
});
