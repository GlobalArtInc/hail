import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

describe('groups', () => {
  it('lists groups and shows the selected group with members and lines', async () => {
    const { container } = renderRoute('/groups/grp_sales');
    const table = await screen.findByRole('table', { name: 'Groups' });
    expect(within(table).getAllByRole('row')).toHaveLength(6);
    const panel = await screen.findByRole('region', { name: 'Sales' });
    expect(await within(panel).findByText('Members (5)')).toBeInTheDocument();
    expect(within(panel).getByText('Show all 5 members')).toBeInTheDocument();
    expect(within(panel).getByText('Sales queue')).toBeInTheDocument();
    expect(within(panel).getByRole('link', { name: 'Edit group policy' })).toHaveAttribute(
      'href',
      '/policies?layer=group&group=grp_sales',
    );
    await expectNoViolations(container);
  });

  it('creates a group and rejects an empty or duplicate name', async () => {
    const { user } = renderRoute('/groups');
    await screen.findByRole('table', { name: 'Groups' });
    await user.click(screen.getByRole('button', { name: 'New group' }));
    const dialog = await screen.findByRole('dialog', { name: 'New group' });
    await user.click(within(dialog).getByRole('button', { name: 'Create group' }));
    expect(within(dialog).getByText('Enter a group name.')).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText('Group name'), 'sales');
    await user.click(within(dialog).getByRole('button', { name: 'Create group' }));
    expect(
      await within(dialog).findByText('A group with this name already exists.'),
    ).toBeInTheDocument();
    await user.clear(within(dialog).getByLabelText('Group name'));
    await user.type(within(dialog).getByLabelText('Group name'), 'Reception');
    await user.click(within(dialog).getByRole('button', { name: 'Create group' }));
    expect(await screen.findByRole('region', { name: 'Reception' })).toBeInTheDocument();
    expect(screen.getByText('Group created.')).toBeInTheDocument();
  });

  it('renames a group', async () => {
    const { user } = renderRoute('/groups/grp_night');
    const panel = await screen.findByRole('region', { name: 'Night shift' });
    await user.click(within(panel).getByRole('button', { name: 'Rename' }));
    const dialog = await screen.findByRole('dialog', { name: 'Rename group' });
    const field = within(dialog).getByLabelText('Group name');
    await user.clear(field);
    await user.type(field, 'Late shift');
    await user.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await screen.findByRole('region', { name: 'Late shift' })).toBeInTheDocument();
  });

  it('confirms deletion with the real consequences', async () => {
    const { user } = renderRoute('/groups/grp_sales');
    const panel = await screen.findByRole('region', { name: 'Sales' });
    await user.click(await within(panel).findByRole('button', { name: 'Delete' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Delete group Sales?' });
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    expect(dialog).toHaveTextContent(
      "5 members lose 1 shared line and the group's 2 policy overrides. Their own accounts and devices are not affected.",
    );
    await user.click(within(dialog).getByRole('button', { name: 'Delete group' }));
    expect(await screen.findByText('Group deleted.')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByRole('link', { name: 'Sales' })).not.toBeInTheDocument();
    });
  });

  it('adds and removes a member', async () => {
    const { user } = renderRoute('/groups/grp_finance');
    const panel = await screen.findByRole('region', { name: 'Finance' });
    await user.click(await within(panel).findByRole('button', { name: 'Add members' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add members to Finance' });
    await user.click(await within(dialog).findByRole('checkbox', { name: /Daniel Okafor/ }));
    await user.click(within(dialog).getByRole('button', { name: 'Add selected' }));
    expect(await within(panel).findByText('Members (2)')).toBeInTheDocument();
    await user.click(await within(panel).findByRole('button', { name: 'Remove Daniel Okafor' }));
    expect(await within(panel).findByText('Members (1)')).toBeInTheDocument();
  });

  it('shows empty, error and loading states', async () => {
    const empty = renderRoute('/groups', { scenario: 'empty' });
    expect(await screen.findByText('No groups yet')).toBeInTheDocument();
    empty.unmount();
    const error = renderRoute('/groups', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load groups")).toBeInTheDocument();
    error.unmount();
    renderRoute('/groups', { scenario: 'loading' });
    expect(await screen.findByText('Loading groups')).toBeInTheDocument();
  });
});
