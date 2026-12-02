import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderRoute } from '../test/render';

describe('audit log', () => {
  it('shows entries newest first with the first change diff expanded', async () => {
    const { container } = renderRoute('/audit');
    const table = await screen.findByRole('table', { name: 'Audit log' });
    const rows = within(table).getAllByRole('row');
    expect(rows.length).toBeGreaterThan(40);
    expect(within(table).getAllByRole('button', { name: 'Details' })[2]).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    const diff = within(table).getByRole('table', { name: 'Changes' });
    expect(within(diff).getByText('srtp')).toBeInTheDocument();
    expect(within(diff).getByText('optional')).toBeInTheDocument();
    expect(within(diff).getByText('required')).toBeInTheDocument();
    expect(screen.getByText(/Secrets are never stored in the log/)).toBeInTheDocument();
    expect(
      screen.getByText(/Newest first · 50 per page · times in UTC\+00:00/),
    ).toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('expands and collapses an entry', async () => {
    const { user } = renderRoute('/audit');
    const table = await screen.findByRole('table', { name: 'Audit log' });
    const buttons = within(table).getAllByRole('button', { name: 'Details' });
    await user.click(buttons[0] as HTMLElement);
    expect(buttons[0]).toHaveAttribute('aria-expanded', 'true');
    await user.click(buttons[0] as HTMLElement);
    expect(buttons[0]).toHaveAttribute('aria-expanded', 'false');
  });

  it('filters by result and by action group', async () => {
    const { user } = renderRoute('/audit');
    await screen.findByRole('table', { name: 'Audit log' });
    await user.selectOptions(screen.getByRole('combobox', { name: 'Result' }), 'Failure');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Action' }), 'Devices');
    expect(await screen.findByText('No events match these filters')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByRole('table', { name: 'Audit log' })).toBeInTheDocument();
  });

  it('pages to older and newer entries', async () => {
    const { user } = renderRoute('/audit');
    await screen.findByRole('table', { name: 'Audit log' });
    expect(screen.getByRole('button', { name: /Newer/ })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: /Older/ }));
    await screen.findByRole('table', { name: 'Audit log' });
    expect(await screen.findByRole('button', { name: /Newer/ })).toBeEnabled();
    await user.click(screen.getByRole('button', { name: /Newer/ }));
    expect(await screen.findByRole('button', { name: /Newer/ })).toBeDisabled();
  });

  it('narrows to the last 24 hours and offers a custom range', async () => {
    const { user } = renderRoute('/audit');
    await screen.findByRole('table', { name: 'Audit log' });
    const before = within(screen.getByRole('table', { name: 'Audit log' })).getAllByRole(
      'row',
    ).length;
    await user.selectOptions(screen.getByRole('combobox', { name: 'Period' }), 'Last 24 hours');
    await screen.findByRole('table', { name: 'Audit log' });
    const after = within(screen.getByRole('table', { name: 'Audit log' })).getAllByRole(
      'row',
    ).length;
    expect(after).toBeLessThan(before);
    await user.selectOptions(screen.getByRole('combobox', { name: 'Period' }), 'Custom range…');
    expect(screen.getByLabelText('From')).toBeInTheDocument();
    expect(screen.getByLabelText('To')).toBeInTheDocument();
  });

  it('marks the dev-mode event with the DEV badge only in dev mode', async () => {
    const hidden = renderRoute('/audit');
    await screen.findByRole('table', { name: 'Audit log' });
    expect(screen.queryByText('Development mode on')).not.toBeInTheDocument();
    hidden.unmount();
    renderRoute('/audit', { devMode: true });
    expect(await screen.findByText('Development mode on')).toBeInTheDocument();
  });

  it('shows empty, error and loading states', async () => {
    const empty = renderRoute('/audit', { scenario: 'empty' });
    expect(await screen.findByText('No events match these filters')).toBeInTheDocument();
    empty.unmount();
    const error = renderRoute('/audit', { scenario: 'error' });
    expect(await screen.findByText("Couldn't load the audit log")).toBeInTheDocument();
    error.unmount();
    renderRoute('/audit', { scenario: 'loading' });
    expect(await screen.findByText('Loading audit log')).toBeInTheDocument();
  });
});
