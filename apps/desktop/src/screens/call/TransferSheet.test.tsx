import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { open, snapshotWith, talking } from '../../test/callHarness';

vi.mock('../../backend/tauri/native', () => ({
  takeDialPrefill: () => Promise.resolve({ ok: true, prefill: null }),
  onDialPrefill: () => Promise.resolve(() => undefined),
}));

async function openSheet(contacts = true) {
  const user = userEvent.setup();
  const call = talking('4');
  const base = snapshotWith([call]);
  const backend = open(contacts ? base : { ...base, contacts: [] }, '#/call');
  await user.click(screen.getByRole('button', { name: 'Transfer' }));
  const sheet = screen.getByRole('dialog', { name: 'Transfer Marcus Chen' });
  return { user, backend, sheet, call };
}

describe('transfer sheet', () => {
  it('transfers a typed number straight away', async () => {
    const { user, backend, sheet } = await openSheet(false);
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), '5551234');
    await user.click(within(sheet).getByRole('button', { name: 'Transfer now' }));
    expect(backend.call('transferNow')).toHaveBeenCalledExactlyOnceWith('4', {
      name: null,
      number: '5551234',
      extension: null,
    });
    expect(backend.call('transferTalkFirst')).not.toHaveBeenCalled();
  });

  it('starts a consultation with the chosen contact', async () => {
    const { user, backend, sheet } = await openSheet();
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), 'priya n');
    await user.click(within(sheet).getByRole('button', { name: 'Talk first' }));
    expect(backend.call('transferTalkFirst')).toHaveBeenCalledTimes(1);
    expect(backend.call('transferTalkFirst').mock.calls[0]?.[0]).toBe('4');
    expect(backend.call('transferTalkFirst').mock.calls[0]?.[1]).toMatchObject({
      name: 'Priya Nair',
    });
  });

  it('picks the typed number with the arrow keys instead of a contact', async () => {
    const { user, backend, sheet } = await openSheet();
    const field = within(sheet).getByRole('combobox', { name: 'Name or number' });
    await user.type(field, '200');
    const options = within(sheet).getAllByRole('option');
    await user.keyboard('{ArrowDown>10/}');
    expect(options.at(-1)).toHaveTextContent('Use 200');
    await user.click(within(sheet).getByRole('button', { name: 'Transfer now' }));
    expect(backend.call('transferNow')).toHaveBeenCalledExactlyOnceWith('4', {
      name: null,
      number: '200',
      extension: null,
    });
  });

  it('sends a double click once and stays disabled until something changes', async () => {
    const { user, backend, sheet } = await openSheet(false);
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), '77');
    await user.dblClick(within(sheet).getByRole('button', { name: 'Transfer now' }));
    expect(backend.call('transferNow')).toHaveBeenCalledTimes(1);
    expect(within(sheet).getByRole('button', { name: 'Transfer now' })).toBeDisabled();
    expect(within(sheet).getByRole('button', { name: 'Talk first' })).toBeDisabled();
  });

  it('keeps nothing to send without a target', async () => {
    const { sheet } = await openSheet(false);
    expect(within(sheet).getByRole('button', { name: 'Transfer now' })).toBeDisabled();
    expect(within(sheet).getByRole('button', { name: 'Talk first' })).toBeDisabled();
  });

  it('closes once the transfer has started', async () => {
    const { user, backend, sheet } = await openSheet(false);
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), '77');
    await user.click(within(sheet).getByRole('button', { name: 'Transfer now' }));
    backend.show({ calls: [talking('4', { transfer: { kind: 'blind', stage: 'requested' } })] });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('shows a target the core refuses under the field, without a banner, and clears it on typing', async () => {
    const { user, backend, sheet } = await openSheet(false);
    const field = within(sheet).getByRole('combobox', { name: 'Name or number' });
    await user.type(field, '7#');
    await user.click(within(sheet).getByRole('button', { name: 'Transfer now' }));
    backend.show({ error: { code: 'invalid-target', detail: null } });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(within(sheet).getByRole('alert')).toHaveTextContent("Hail can't dial that");
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(document.querySelector('.banner-title')).toBeNull();
    expect(within(sheet).getByRole('button', { name: 'Transfer now' })).toBeEnabled();
    await user.type(field, '9');
    expect(backend.call('dismissError')).toHaveBeenCalledTimes(1);
  });

  it('closes on another refusal so that the banner can be read', async () => {
    const { user, backend, sheet } = await openSheet(false);
    await user.type(within(sheet).getByRole('combobox', { name: 'Name or number' }), '77');
    await user.click(within(sheet).getByRole('button', { name: 'Transfer now' }));
    backend.show({ error: { code: 'command-failed', detail: 'refused' } });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent(
      "That can't be done in the call's current state.",
    );
  });
});
