import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { problem } from '../api/errors';
import { createApi, renderRoute } from '../test/render';

const CONFLICT = 'Someone else changed this while you were editing.';

describe('stale versions', () => {
  it('shows the conflict on a profile edit and reloads the current profile', async () => {
    const prepared = createApi();
    const { user } = renderRoute('/users/usr_ana', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit profile' });
    const current = await prepared.api.getUser('usr_ana');
    await prepared.api.updateUser(
      'usr_ana',
      { display_name: 'Ana Changed Elsewhere' },
      current.etag,
    );
    const name = within(dialog).getByLabelText('Display name');
    await user.clear(name);
    await user.type(name, 'Ana Mine');
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText(new RegExp(CONFLICT))).toBeInTheDocument();
    expect(within(dialog).getByText(/precondition_failed/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Reload' }));
    expect(
      await screen.findByRole('heading', { name: 'Ana Changed Elsewhere', level: 1 }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: 'Edit profile' })).not.toBeInTheDocument();
  });

  it('shows the conflict on a group rename and reloads the current name', async () => {
    const prepared = createApi();
    const { user } = renderRoute('/groups/grp_night', { prepared });
    const panel = await screen.findByRole('region', { name: 'Night shift' });
    await user.click(within(panel).getByRole('button', { name: 'Rename' }));
    const dialog = await screen.findByRole('dialog', { name: 'Rename group' });
    const current = await prepared.api.getGroup('grp_night');
    await prepared.api.updateGroup('grp_night', { name: 'Evening shift' }, current.etag);
    const field = within(dialog).getByLabelText('Group name');
    await user.clear(field);
    await user.type(field, 'Late shift');
    await user.click(within(dialog).getByRole('button', { name: 'Rename' }));
    expect(await within(dialog).findByText(new RegExp(CONFLICT))).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Reload' }));
    expect(await screen.findByRole('region', { name: 'Evening shift' })).toBeInTheDocument();
  });

  it('treats a missing precondition like a conflict and offers the reload', async () => {
    const prepared = createApi();
    prepared.api.updateUser = () => Promise.reject(problem(428, 'precondition_required'));
    const { user } = renderRoute('/users/usr_ana', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit profile' });
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText(new RegExp(CONFLICT))).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Reload' })).toBeInTheDocument();
  });
});

describe('refusals', () => {
  it('explains that the last active administrator cannot be disabled', async () => {
    const prepared = createApi();
    prepared.api.disableUser = () => Promise.reject(problem(409, 'last_admin'));
    const { user } = renderRoute('/users/usr_ana', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Disable user' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Disable user' }));
    expect(
      await within(dialog).findByText(/This is the last active administrator/),
    ).toBeInTheDocument();
  });

  it('shows a no-access screen when the session is refused with 403', async () => {
    const prepared = createApi();
    prepared.api.getSession = () =>
      Promise.reject(problem(403, 'forbidden', { request_id: 'R42' }));
    renderRoute('/users', { prepared });
    expect(
      await screen.findByRole('heading', { name: 'No access to the console' }),
    ).toBeInTheDocument();
    expect(screen.getByText(/request R42/)).toBeInTheDocument();
  });

  it('shows the permission text instead of a retry when a list is forbidden', async () => {
    const prepared = createApi();
    prepared.api.listUsers = () => Promise.reject(problem(403, 'forbidden'));
    renderRoute('/users', { prepared });
    expect(await screen.findByText("You don't have permission to do this.")).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    });
  });

  it('sends the administrator to the sign-in page when a change meets a 401', async () => {
    const prepared = createApi();
    prepared.api.disableUser = () => Promise.reject(problem(401, 'unauthenticated'));
    const { user } = renderRoute('/users/usr_ana', { prepared });
    await user.click(await screen.findByRole('button', { name: 'Disable user' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Disable user' }));
    expect(await screen.findByRole('heading', { name: /^Sign in to/ })).toBeInTheDocument();
  });
});
