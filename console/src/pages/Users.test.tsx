import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

describe('users', () => {
  it('lists the first page without accessibility violations', async () => {
    const { container } = renderRoute('/users');
    const table = await screen.findByRole('table', { name: 'Users' });
    expect(within(table).getAllByRole('row')).toHaveLength(11);
    expect(screen.getByText('1–10 of 12')).toBeInTheDocument();
    expect(screen.getByText('12 users')).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('pages on and back', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getByRole('button', { name: /Next/ }));
    expect(await screen.findByText('11–12 of 12')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Previous/ }));
    expect(await screen.findByText('1–10 of 12')).toBeInTheDocument();
  });

  it('searches by name', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.type(screen.getByRole('searchbox', { name: 'Search by name or e-mail' }), 'ribeiro');
    expect(await screen.findByText('1 user')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Ana Ribeiro' })).toBeInTheDocument();
  });

  it('keeps search, filters and page in the address so back restores them', async () => {
    const { user, router } = renderRoute('/users?status=active');
    await screen.findByRole('table', { name: 'Users' });
    expect(screen.getByRole('combobox', { name: 'Status' })).toHaveValue('active');
    const search = screen.getByRole('searchbox', { name: 'Search by name or e-mail' });
    await user.type(search, 'ribeiro');
    expect(await screen.findByText('1 user')).toBeInTheDocument();
    await waitFor(() => {
      expect(router.state.location.search).toBe('?status=active&q=ribeiro');
    });
    expect(router.state.historyAction).toBe('REPLACE');
    await user.click(screen.getByRole('link', { name: 'Ana Ribeiro' }));
    expect(
      await screen.findByRole('heading', { name: 'Ana Ribeiro', level: 1 }),
    ).toBeInTheDocument();
    await act(() => router.navigate(-1));
    expect(await screen.findByText('1 user')).toBeInTheDocument();
    expect(screen.getByRole('searchbox', { name: 'Search by name or e-mail' })).toHaveValue(
      'ribeiro',
    );
    expect(screen.getByRole('combobox', { name: 'Status' })).toHaveValue('active');
  });

  it('keeps a filter chosen while the search is still being typed', async () => {
    const { user, router } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.type(screen.getByRole('searchbox', { name: 'Search by name or e-mail' }), 'an');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Status' }), 'Active');
    await waitFor(() => {
      expect(router.state.location.search).toBe('?status=active&q=an');
    });
  });

  it('puts the page cursor in the address', async () => {
    const { user, router } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getByRole('button', { name: /Next/ }));
    expect(await screen.findByText('11–12 of 12')).toBeInTheDocument();
    expect(router.state.location.search).toMatch(/^\?cursor=/);
    await act(() => router.navigate(-1));
    expect(await screen.findByText('1–10 of 12')).toBeInTheDocument();
  });

  it('shows no-results and clears the filters', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.type(screen.getByRole('searchbox', { name: 'Search by name or e-mail' }), 'zzzz');
    expect(await screen.findByText('No users match these filters')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByText('12 users')).toBeInTheDocument();
  });

  it('filters by status', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.selectOptions(screen.getByRole('combobox', { name: 'Status' }), 'Locked out');
    expect(await screen.findByText('1 user')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Lena Novak' })).toBeInTheDocument();
  });

  it('validates the add-user form and shows the one-time password once', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getAllByRole('button', { name: 'Add user' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'Add user' });
    await user.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(within(dialog).getByText('Enter a display name.')).toBeInTheDocument();
    const email = within(dialog).getByLabelText('E-mail');
    expect(email).toHaveAttribute('aria-invalid', 'true');
    await user.type(within(dialog).getByLabelText('Display name'), 'Hana Test');
    await user.type(email, 'hana.test@example');
    await user.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(
      within(dialog).getByText('Enter a full e-mail address, for example name@example.com.'),
    ).toBeInTheDocument();
    await user.type(email, '.com');
    await user.click(within(dialog).getByRole('button', { name: 'Add user' }));
    const reveal = await screen.findByRole('dialog', { name: 'New one-time password' });
    const shown = within(reveal).getByLabelText<HTMLInputElement>('One-time password');
    expect(shown).toHaveAttribute('readonly');
    expect(shown.value).toMatch(/^[a-z2-9]{4}(-[a-z2-9]{4}){6}$/);
    expect(shown.getAttribute('value')).toBeNull();
    expect(within(reveal).getByText(/^Give this password to Hana Test/)).toBeInTheDocument();
    await user.click(within(reveal).getByRole('checkbox', { name: 'I have copied the password' }));
    await user.click(within(reveal).getByRole('button', { name: 'Done' }));
    expect(screen.queryByLabelText('One-time password')).not.toBeInTheDocument();
    expect(await screen.findByText('13 users')).toBeInTheDocument();
  });

  it('keeps the one-time password open until the administrator confirms the copy', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getByRole('button', { name: 'Actions for Ana Ribeiro' }));
    await user.click(screen.getByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    const reveal = await screen.findByRole('dialog', { name: 'New one-time password' });
    await user.keyboard('{Escape}');
    const close = within(reveal).getByRole('button', { name: 'Close' });
    expect(close).toBeDisabled();
    expect(within(reveal).getByRole('button', { name: 'Done' })).toBeDisabled();
    expect(screen.getByRole('dialog', { name: 'New one-time password' })).toBeInTheDocument();
    await user.click(within(reveal).getByRole('checkbox', { name: 'I have copied the password' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: 'New one-time password' })).not.toBeInTheDocument();
  });

  it('reports a taken e-mail on the field', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getAllByRole('button', { name: 'Add user' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'Add user' });
    await user.type(within(dialog).getByLabelText('Display name'), 'Another Ana');
    await user.type(within(dialog).getByLabelText('E-mail'), 'ANA.RIBEIRO@example.com');
    await user.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(
      await within(dialog).findByText('A user with this e-mail already exists.'),
    ).toBeInTheDocument();
  });

  it('disables a user from the row menu after an honest confirmation', async () => {
    const { user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getByRole('button', { name: 'Actions for Ana Ribeiro' }));
    await user.click(screen.getByRole('menuitem', { name: 'Disable user' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Disable Ana Ribeiro?' });
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    expect(
      within(dialog).getByText(
        'A SIP password copied from a device keeps working on the PBX until you change it there.',
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/Ana Ribeiro is signed out on 2 devices within seconds/),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Disable user' }));
    expect(await screen.findByText('User disabled.')).toBeInTheDocument();
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });

  it('shows the empty state with an add button', async () => {
    renderRoute('/users', { scenario: 'empty' });
    expect(await screen.findByText('No users yet')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add user' }).length).toBeGreaterThan(1);
  });

  it('shows the error state and the loading status', async () => {
    renderRoute('/users', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load users")).toBeInTheDocument();
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });

  it('shows a loading status while the list is pending', async () => {
    renderRoute('/users', { scenario: 'loading' });
    expect(await screen.findByText('Loading users')).toBeInTheDocument();
  });
});
