import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';
import { CALL_FROM_STORAGE_KEY } from '../../preferences/callFrom';

function renderKeypad(scenario: string) {
  window.location.hash = '#/keypad';
  const backend = new MockBackend(scenario);
  const view = render(<App backend={backend} showDevTools={false} />);
  return Object.assign(backend, { view });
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

describe('dialer call from memory', () => {
  const FROM = 'Call from';

  it('keeps the last choice when the screen is left and opened again', async () => {
    const user = userEvent.setup();
    const first = renderKeypad('ready');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-line');
    await user.selectOptions(screen.getByLabelText(FROM), 'acc-sales-queue');
    expect(window.localStorage.getItem(CALL_FROM_STORAGE_KEY)).toBe('acc-sales-queue');
    first.view.unmount();
    renderKeypad('ready');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-queue');
  });

  it('starts from the choice saved in an earlier session and calls from it', async () => {
    const user = userEvent.setup();
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, 'acc-sales-queue');
    const backend = renderKeypad('ready');
    const place = vi.spyOn(backend.actions, 'placeCall');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-queue');
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '2002{Enter}');
    expect(place).toHaveBeenCalledOnce();
    expect(place.mock.calls[0]?.[0]).toBe('acc-sales-queue');
  });

  it('silently returns to the default when the saved account is gone', () => {
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, 'removed');
    renderKeypad('ready');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-line');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('keeps working for the session when the storage refuses the choice', async () => {
    const user = userEvent.setup();
    const refuse = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('denied');
    });
    const first = renderKeypad('ready');
    await user.selectOptions(screen.getByLabelText(FROM), 'acc-sales-queue');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-queue');
    first.view.unmount();
    renderKeypad('ready');
    expect(screen.getByLabelText(FROM)).toHaveValue('acc-sales-queue');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    refuse.mockRestore();
  });
});
