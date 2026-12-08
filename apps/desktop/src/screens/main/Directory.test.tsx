import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../backend/mock/MockBackend';
import type { DirectorySearchResult } from '../../backend/types';
import { CALL_FROM_STORAGE_KEY } from '../../preferences/callFrom';
import { deferred, found, person, renderApp, watchConsole } from '../../test/lookupHarness';

const SEARCH = { name: 'Search people and numbers' };
const FAKE_TIMERS = ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] as const;

function answering(...results: DirectorySearchResult[]) {
  return (backend: MockBackend) => {
    const search = vi.spyOn(backend, 'searchDirectory');
    for (const result of results) {
      search.mockResolvedValueOnce(result);
    }
    search.mockResolvedValue(found([]));
  };
}

async function settle(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

function type(text: string) {
  fireEvent.change(screen.getByRole('searchbox', SEARCH), { target: { value: text } });
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('directory search input', () => {
  it('asks for more characters and sends nothing below the minimum', async () => {
    vi.useFakeTimers({ toFake: [...FAKE_TIMERS] });
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering()(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    expect(
      screen.getByText('Type at least 2 characters of a name, extension or e-mail.'),
    ).toBeInTheDocument();
    type(' a ');
    await settle(1000);
    expect(search).not.toHaveBeenCalled();
  });

  it('waits 250 ms after the last key and sends the normalised text once', async () => {
    vi.useFakeTimers({ toFake: [...FAKE_TIMERS] });
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering()(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    type('pri');
    await settle(200);
    type('  priya \t n ');
    await settle(249);
    expect(search).not.toHaveBeenCalled();
    await settle(1);
    expect(search).toHaveBeenCalledExactlyOnceWith({ text: 'priya n', cursor: null, limit: null });
  });

  it('keeps the query out of the console and the address', async () => {
    const logs = watchConsole();
    const user = userEvent.setup();
    renderApp('ready', '#/directory', answering(found([])));
    await user.type(screen.getByRole('searchbox', SEARCH), 'secret-name');
    await screen.findByText('Nobody matches “secret-name”');
    expect(window.location.hash).toBe('#/directory');
    for (const log of logs) {
      expect(log).not.toHaveBeenCalled();
    }
  });
});

describe('directory results', () => {
  it('lists name, numbers, e-mail and source, and offers no favourites', async () => {
    const user = userEvent.setup();
    renderApp(
      'ready',
      '#/directory',
      answering(
        found([
          person('u1', 'Ann Lee', { extensions: ['201', '202'], email: 'ann@example.org' }),
          person('u2', 'Anna Mo', { extensions: [], email: null }),
        ]),
      ),
    );
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    const listbox = await screen.findByRole('listbox', { name: 'Directory' });
    expect(within(listbox).getAllByRole('option')).toHaveLength(2);
    const details = screen.getByRole('complementary', { name: 'Contact details' });
    expect(details).toHaveTextContent('Ann Lee');
    expect(details).toHaveTextContent('201');
    expect(details).toHaveTextContent('202');
    expect(details).toHaveTextContent('ann@example.org');
    expect(details).toHaveTextContent('hail.example.org');
    expect(screen.queryByRole('button', { name: 'Favourite' })).not.toBeInTheDocument();
    expect(within(listbox).getAllByRole('button', { name: /^Call / })).toHaveLength(1);
  });

  it('places a call to the extension of the entry', async () => {
    const user = userEvent.setup();
    let place = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(found([person('u1', 'Ann Lee')]))(backend);
      place = vi.spyOn(backend.actions, 'placeCall');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    await user.click(await screen.findByRole('button', { name: 'Call Ann Lee' }));
    expect(place).toHaveBeenCalledExactlyOnceWith('acc-sales-line', {
      name: 'Ann Lee',
      number: '2001',
      extension: '2001',
    });
  });

  it('places the call from the account last chosen in Call from', async () => {
    const user = userEvent.setup();
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, 'acc-sales-queue');
    let place = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(found([person('u1', 'Ann Lee')]))(backend);
      place = vi.spyOn(backend.actions, 'placeCall');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    await user.click(await screen.findByRole('button', { name: 'Call Ann Lee' }));
    expect(place.mock.calls[0]?.[0]).toBe('acc-sales-queue');
  });

  it('shows an empty result and the loading state', async () => {
    const user = userEvent.setup();
    const pending = deferred<DirectorySearchResult>();
    renderApp('ready', '#/directory', (backend) => {
      vi.spyOn(backend, 'searchDirectory').mockReturnValue(pending.promise);
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'zz');
    expect(await screen.findByText('Searching')).toBeInTheDocument();
    await act(async () => {
      pending.resolve(found([]));
      await pending.promise;
    });
    expect(screen.getByText('Nobody matches “zz”')).toBeInTheDocument();
  });

  it('continues from the cursor and never repeats an entry', async () => {
    const user = userEvent.setup();
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(
        found([person('u1', 'Ann One'), person('u2', 'Ann Two')], 'next-1'),
        found([person('u2', 'Ann Two'), person('u3', 'Ann Three')], null),
      )(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    await user.click(await screen.findByRole('button', { name: 'Show more' }));
    await screen.findByRole('option', { name: /Ann Three/ });
    expect(search).toHaveBeenLastCalledWith({ text: 'ann', cursor: 'next-1', limit: null });
    expect(within(screen.getByRole('listbox')).getAllByRole('option')).toHaveLength(3);
    expect(screen.queryByRole('button', { name: 'Show more' })).not.toBeInTheDocument();
  });

  it('shows only the answer to the newest query and ignores superseded ones', async () => {
    const user = userEvent.setup();
    const first = deferred<DirectorySearchResult>();
    const second = deferred<DirectorySearchResult>();
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      search = vi
        .spyOn(backend, 'searchDirectory')
        .mockReturnValueOnce(first.promise)
        .mockReturnValueOnce(second.promise);
    });
    const field = screen.getByRole('searchbox', SEARCH);
    await user.type(field, 'an');
    await screen.findByText('Searching');
    await user.type(field, 'n');
    await act(async () => {
      first.resolve({ status: 'superseded' });
      await first.promise;
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByText('Searching')).toBeInTheDocument();
    await waitFor(() => {
      expect(search).toHaveBeenCalledTimes(2);
    });
    await act(async () => {
      second.resolve(found([person('u9', 'Ann Nine')]));
      await second.promise;
    });
    expect(await screen.findByRole('option', { name: /Ann Nine/ })).toBeInTheDocument();
  });

  it('drops a late answer to an older query', async () => {
    const user = userEvent.setup();
    const first = deferred<DirectorySearchResult>();
    renderApp('ready', '#/directory', (backend) => {
      vi.spyOn(backend, 'searchDirectory')
        .mockReturnValueOnce(first.promise)
        .mockResolvedValue(found([person('u2', 'Newer Hit')]));
    });
    const field = screen.getByRole('searchbox', SEARCH);
    await user.type(field, 'ol');
    await screen.findByText('Searching');
    await user.type(field, 'd');
    await screen.findByRole('option', { name: /Newer Hit/ });
    await act(async () => {
      first.resolve(found([person('u1', 'Older Hit')]));
      await first.promise;
    });
    expect(screen.queryByRole('option', { name: /Older Hit/ })).not.toBeInTheDocument();
    expect(screen.getByRole('option', { name: /Newer Hit/ })).toBeInTheDocument();
  });
});

describe('directory problems', () => {
  it('ignores a late failure of an older query', async () => {
    const user = userEvent.setup();
    const first = deferred<DirectorySearchResult>();
    renderApp('ready', '#/directory', (backend) => {
      vi.spyOn(backend, 'searchDirectory')
        .mockReturnValueOnce(first.promise)
        .mockResolvedValue(found([person('u2', 'Newer Hit')]));
    });
    const field = screen.getByRole('searchbox', SEARCH);
    await user.type(field, 'ol');
    await screen.findByText('Searching');
    await user.type(field, 'd');
    await screen.findByRole('option', { name: /Newer Hit/ });
    await act(async () => {
      first.reject('failed');
      await first.promise.catch(() => undefined);
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('option', { name: /Newer Hit/ })).toBeInTheDocument();
  });

  it('counts the wait down on rate limiting, keeps the field usable and allows a retry at zero', async () => {
    vi.useFakeTimers({ toFake: [...FAKE_TIMERS] });
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(
        { status: 'rate-limited', retryAfterSecs: 3 },
        found([person('u1', 'Ann Lee')]),
      )(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    type('ann');
    await settle(250);
    expect(screen.getByRole('heading', { name: 'Too many searches' })).toBeInTheDocument();
    expect(screen.getByText('You can search again in 3 seconds.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeDisabled();
    expect(screen.getByRole('searchbox', SEARCH)).toBeEnabled();
    await settle(1000);
    expect(screen.getByText('You can search again in 2 seconds.')).toBeInTheDocument();
    await settle(2000);
    expect(screen.getByText('You can search again.')).toBeInTheDocument();
    const retry = screen.getByRole('button', { name: 'Try again' });
    expect(retry).toBeEnabled();
    fireEvent.click(retry);
    await settle(0);
    expect(search).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('option', { name: /Ann Lee/ })).toBeInTheDocument();
  });

  it('offers an immediate retry when the server named no wait', async () => {
    const user = userEvent.setup();
    renderApp('ready', '#/directory', answering({ status: 'rate-limited', retryAfterSecs: null }));
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    expect(await screen.findByRole('heading', { name: 'Too many searches' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeEnabled();
  });

  it('says the server cannot be reached and repeats the same request on retry', async () => {
    const user = userEvent.setup();
    let search = vi.fn();
    renderApp('ready', '#/directory', (backend) => {
      answering(
        { status: 'unavailable', retryAfterSecs: null },
        found([person('u1', 'Ann Lee')]),
      )(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    expect(
      await screen.findByRole('heading', { name: "The directory can't be reached" }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('option', { name: /Ann Lee/ })).toBeInTheDocument();
    expect(search).toHaveBeenNthCalledWith(2, { text: 'ann', cursor: null, limit: null });
  });

  it('shows a failed search instead of freezing when the command is refused', async () => {
    const user = userEvent.setup();
    renderApp('ready', '#/directory', (backend) => {
      vi.spyOn(backend, 'searchDirectory').mockRejectedValue('not_signed_in');
    });
    await user.type(screen.getByRole('searchbox', SEARCH), 'ann');
    expect(
      await screen.findByRole('heading', { name: "Couldn't search the directory" }),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeEnabled();
  });

  it('does not search while offline', async () => {
    vi.useFakeTimers({ toFake: [...FAKE_TIMERS] });
    let search = vi.fn();
    renderApp('offline', '#/directory', (backend) => {
      answering()(backend);
      search = vi.spyOn(backend, 'searchDirectory');
    });
    type('ann');
    await settle(1000);
    expect(screen.getByText('Directory needs a connection')).toBeInTheDocument();
    expect(search).not.toHaveBeenCalled();
  });
});
