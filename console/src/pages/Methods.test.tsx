import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

describe('sign-in methods', () => {
  it('keeps the last enabled method on and explains why', async () => {
    const { container } = renderRoute('/methods');
    const toggle = await screen.findByRole('switch', { name: 'Enabled' });
    expect(toggle).toBeChecked();
    expect(toggle).toBeDisabled();
    expect(toggle).toHaveAccessibleDescription(
      /The last enabled method can't be turned off from here/,
    );
    expect(
      screen.getByText(/Shown to users as “Hail account” · ID local · used by 11 users/),
    ).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('warns when no method is enabled and allows turning Password on', async () => {
    const { user } = renderRoute('/methods', { scenario: 'empty' });
    expect(await screen.findByText('No sign-in method is enabled')).toBeInTheDocument();
    await user.click(screen.getByRole('switch', { name: 'Enabled' }));
    expect(await screen.findByText('Sign-in method saved.')).toBeInTheDocument();
    expect(screen.queryByText('No sign-in method is enabled')).not.toBeInTheDocument();
  });

  it('validates and saves the password settings', async () => {
    const { user } = renderRoute('/methods');
    const form = await screen.findByRole('form', { name: 'Password settings' });
    const minimum = within(form).getByLabelText('Minimum length');
    await user.clear(minimum);
    await user.type(minimum, '4');
    await user.click(within(form).getByRole('button', { name: 'Save changes' }));
    expect(within(form).getByText('Enter a whole number from 8 to 128.')).toBeInTheDocument();
    await user.clear(minimum);
    await user.type(minimum, '14');
    await user.click(within(form).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText('Sign-in method saved.')).toBeInTheDocument();
    expect(await screen.findByLabelText('Minimum length')).toHaveValue('14');
  });

  it('shows error and loading states', async () => {
    const error = renderRoute('/methods', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load sign-in methods")).toBeInTheDocument();
    error.unmount();
    renderRoute('/methods', { scenario: 'loading' });
    expect(await screen.findByText('Loading sign-in methods')).toBeInTheDocument();
  });
});
