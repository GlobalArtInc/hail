import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';

function renderKeypad(scenario: string) {
  window.location.hash = '#/keypad';
  const backend = new MockBackend(scenario);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('dialer account state', () => {
  it('explains an empty account list and leads to the accounts settings', async () => {
    const user = userEvent.setup();
    renderKeypad('no-accounts');
    expect(screen.getByRole('heading', { name: 'No accounts to call from' })).toBeInTheDocument();
    expect(screen.getByText(/Example Corp hasn't given you a line yet/)).toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Number or name' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'Add personal account' }));
    expect(window.location.hash).toBe('#/settings/accounts');
  });

  it('blocks a call from the selected account when it is not registered', async () => {
    const user = userEvent.setup();
    const backend = renderKeypad('failed');
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '2002');
    expect(screen.getByRole('button', { name: 'Call' })).toBeEnabled();
    await user.selectOptions(screen.getByLabelText('Call from'), 'acc-sales-line');
    const call = screen.getByRole('button', { name: 'Call' });
    expect(call).toBeDisabled();
    const reason = document.getElementById(call.getAttribute('aria-describedby') ?? '');
    expect(reason).toHaveTextContent("This account isn't registered");
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '{Enter}');
    expect(backend.getSnapshot().calls).toHaveLength(0);
  });
});
