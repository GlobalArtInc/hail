import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../backend/mock/MockBackend';
import type { DirectoryEntry } from '../../backend/types';
import { found, person, renderApp } from '../../test/lookupHarness';

const SEARCH = { name: 'Search people and numbers' };
const ID = '6f1c1c2e-0a53-4f6e-9a57-3a1b7d0c0004';
const TOKEN = 'h0123456789abcdef';

function answering(...entries: DirectoryEntry[]) {
  return (backend: MockBackend) => {
    vi.spyOn(backend, 'searchDirectory').mockResolvedValue(found(entries));
  };
}

async function search(...entries: DirectoryEntry[]) {
  const user = userEvent.setup();
  const backend = renderApp('ready', '#/directory', answering(...entries));
  await user.type(screen.getByRole('searchbox', SEARCH), 'pri');
  const listbox = await screen.findByRole('listbox', { name: 'Directory' });
  const details = screen.getByRole('complementary', { name: 'Contact details' });
  return { backend, listbox, details };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('directory pictures', () => {
  it('layers the picture over the initials in the row and in the details', async () => {
    const { listbox, details } = await search(person(ID, 'Priya Nair', { avatar: TOKEN }));
    const row = within(listbox).getByRole('option');
    expect(row.querySelector('.avatar img')).toHaveAttribute('alt', '');
    expect(row.querySelector('.avatar')).toHaveTextContent('PN');
    expect(details.querySelector('.avatar img')).toHaveAttribute('alt', '');
    expect(details.querySelector('.avatar')).toHaveTextContent('PN');
  });

  it('asks the backend with the id and the token of the entry', async () => {
    const user = userEvent.setup();
    let ask = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(person(ID, 'Priya Nair', { avatar: TOKEN }))(backend);
      ask = vi.spyOn(backend, 'avatarUrl');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'pri');
    await screen.findByRole('listbox', { name: 'Directory' });
    expect(ask).toHaveBeenCalledWith(ID, TOKEN);
  });

  it('keeps the initials for an entry without a token', async () => {
    const { listbox, details } = await search(person(ID, 'Priya Nair', { avatar: null }));
    expect(within(listbox).getByRole('option').querySelector('.avatar img')).toBeNull();
    expect(details.querySelector('.avatar img')).toBeNull();
    expect(details.querySelector('.avatar')).toHaveTextContent('PN');
  });

  it('draws no picture when the backend refuses the id', async () => {
    const { listbox, details } = await search(person('u1', 'Priya Nair', { avatar: TOKEN }));
    expect(within(listbox).getByRole('option').querySelector('.avatar img')).toBeNull();
    expect(details.querySelector('.avatar img')).toBeNull();
  });
});
