import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../backend/mock/MockBackend';
import { CALL_FROM_STORAGE_KEY } from '../../preferences/callFrom';
import { deferred, historyEntry, page, renderApp, watchConsole } from '../../test/lookupHarness';

const SEARCH = { name: 'Search calls by name or number' };

function serving(...pages: ReturnType<typeof page>[]) {
  return (backend: MockBackend) => {
    const load = vi.spyOn(backend, 'historyPage');
    for (const next of pages) {
      load.mockResolvedValueOnce(next);
    }
    load.mockResolvedValue(page([]));
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('history list', () => {
  it('shows the loading state, then every kind of entry', async () => {
    const pending = deferred<ReturnType<typeof page>>();
    renderApp('empty-history', '#/recents', (backend) => {
      vi.spyOn(backend, 'historyPage').mockReturnValue(pending.promise);
    });
    expect(await screen.findByText('Loading history')).toBeInTheDocument();
    await act(async () => {
      pending.resolve(
        page([
          historyEntry('1', { direction: 'outgoing', outcome: 'answered' }),
          historyEntry('2', { outcome: 'answered' }),
          historyEntry('3', { outcome: 'missed' }),
          historyEntry('4', { outcome: 'rejected' }),
          historyEntry('5', { direction: 'outgoing', outcome: 'no-answer' }),
        ]),
      );
      await pending.promise;
    });
    const rows = screen.getAllByRole('listitem');
    const kinds = rows.map(
      (row) =>
        within(row).getAllByText(/^(Outgoing|Incoming|Missed|Declined|No answer)$/)[0]?.textContent,
    );
    expect(kinds).toEqual(['Outgoing', 'Incoming', 'Missed', 'Declined', 'No answer']);
  });

  it('tells an empty history from an empty search', async () => {
    const user = userEvent.setup();
    renderApp('empty-history', '#/recents', serving());
    expect(await screen.findByText('No calls yet')).toBeInTheDocument();
    await user.type(screen.getByRole('searchbox', SEARCH), 'zzz');
    expect(await screen.findByText('No calls match “zzz”')).toBeInTheDocument();
  });

  it('reports a failed load and loads again on retry', async () => {
    const user = userEvent.setup();
    renderApp('empty-history', '#/recents', (backend) => {
      vi.spyOn(backend, 'historyPage')
        .mockRejectedValueOnce(new Error('failed'))
        .mockResolvedValue(page([historyEntry('1')]));
    });
    expect(await screen.findByText("Couldn't load the history")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Caller 1')).toBeInTheDocument();
  });

  it('continues from the cursor of the last page and never repeats an entry', async () => {
    const user = userEvent.setup();
    let load = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      serving(
        page([historyEntry('1'), historyEntry('2')], 'cursor-1'),
        page([historyEntry('2'), historyEntry('3')], null),
      )(backend);
      load = vi.spyOn(backend, 'historyPage');
    });
    await user.click(await screen.findByRole('button', { name: 'Show older calls' }));
    await screen.findByText('Caller 3');
    expect(load).toHaveBeenLastCalledWith({ cursor: 'cursor-1', search: null });
    expect(screen.getAllByText(/^Caller \d$/).map((node) => node.textContent)).toEqual([
      'Caller 1',
      'Caller 2',
      'Caller 3',
    ]);
    expect(screen.queryByRole('button', { name: 'Show older calls' })).not.toBeInTheDocument();
  });

  it('shows only the answer to the latest search when an older one arrives late', async () => {
    const user = userEvent.setup();
    const early = deferred<ReturnType<typeof page>>();
    const late = deferred<ReturnType<typeof page>>();
    let load = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      load = vi.spyOn(backend, 'historyPage').mockImplementation(({ search }) => {
        if (search === 'a') {
          return early.promise;
        }
        if (search === 'ab') {
          return late.promise;
        }
        return Promise.resolve(page([]));
      });
    });
    const field = screen.getByRole('searchbox', SEARCH);
    await user.type(field, 'a');
    await waitFor(() => {
      expect(load).toHaveBeenLastCalledWith({ cursor: null, search: 'a' });
    });
    await user.type(field, 'b');
    await waitFor(() => {
      expect(load).toHaveBeenLastCalledWith({ cursor: null, search: 'ab' });
    });
    await act(async () => {
      late.resolve(
        page([historyEntry('2', { party: { name: 'Abby', number: '1002', extension: null } })]),
      );
      await late.promise;
    });
    expect(await screen.findByText('Abby')).toBeInTheDocument();
    await act(async () => {
      early.resolve(
        page([historyEntry('1', { party: { name: 'Alan', number: '1001', extension: null } })]),
      );
      await early.promise;
    });
    expect(screen.queryByText('Alan')).not.toBeInTheDocument();
    expect(screen.getByText('Abby')).toBeInTheDocument();
  });

  it('says there are no missed calls when the filter leaves nothing', async () => {
    const user = userEvent.setup();
    renderApp('empty-history', '#/recents', serving(page([historyEntry('1')])));
    await user.click(await screen.findByRole('radio', { name: 'Missed' }));
    expect(screen.getByText('No missed calls')).toBeInTheDocument();
    expect(screen.queryByText('No calls yet')).not.toBeInTheDocument();
  });

  it('joins the place and the account label without a dangling separator', async () => {
    renderApp(
      'empty-history',
      '#/recents',
      serving(
        page([
          historyEntry('1', {
            party: { name: 'Ana', number: '201', extension: '201' },
            accountId: 'gone',
          }),
          historyEntry('2', {
            party: { name: 'Bo', number: '202', extension: '202' },
            accountId: 'acc-sales-line',
          }),
        ]),
      ),
    );
    expect(await screen.findByText('Ext. 201')).toBeInTheDocument();
    expect(screen.getByText('Ext. 202 · Sales line')).toBeInTheDocument();
  });

  it('searches after a pause with the normalised text and starts from the first page', async () => {
    vi.useFakeTimers({
      toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
    });
    let load = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      serving()(backend);
      load = vi.spyOn(backend, 'historyPage');
    });
    fireEvent.change(screen.getByRole('searchbox', SEARCH), { target: { value: '  ali   ce ' } });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(249);
    });
    expect(load).not.toHaveBeenCalledWith({ cursor: null, search: 'ali ce' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(load).toHaveBeenLastCalledWith({ cursor: null, search: 'ali ce' });
  });

  it('keeps the search text out of the console and the address', async () => {
    const logs = watchConsole();
    const user = userEvent.setup();
    renderApp('empty-history', '#/recents', serving());
    await user.type(screen.getByRole('searchbox', SEARCH), 'secret-name');
    await screen.findByText('No calls match “secret-name”');
    expect(window.location.hash).toBe('#/recents');
    for (const log of logs) {
      expect(log).not.toHaveBeenCalled();
    }
  });
});

describe('history actions', () => {
  it('removes one entry by id and keeps the rest', async () => {
    const user = userEvent.setup();
    let remove = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      serving(page([historyEntry('1'), historyEntry('2')]))(backend);
      remove = vi.spyOn(backend, 'deleteHistoryEntry').mockResolvedValue(undefined);
    });
    await user.click(await screen.findByRole('button', { name: 'Remove Caller 1 from history' }));
    expect(remove).toHaveBeenCalledExactlyOnceWith('1');
    await waitFor(() => {
      expect(screen.queryByText('Caller 1')).not.toBeInTheDocument();
    });
    expect(screen.getByText('Caller 2')).toBeInTheDocument();
  });

  it('does not bring back an entry removed while older calls load', async () => {
    const user = userEvent.setup();
    const older = deferred<ReturnType<typeof page>>();
    renderApp('empty-history', '#/recents', (backend) => {
      vi.spyOn(backend, 'historyPage')
        .mockResolvedValueOnce(page([historyEntry('1'), historyEntry('2')], 'cursor-1'))
        .mockReturnValueOnce(older.promise);
      vi.spyOn(backend, 'deleteHistoryEntry').mockResolvedValue(undefined);
    });
    await user.click(await screen.findByRole('button', { name: 'Show older calls' }));
    await user.click(screen.getByRole('button', { name: 'Remove Caller 1 from history' }));
    await waitFor(() => {
      expect(screen.queryByText('Caller 1')).not.toBeInTheDocument();
    });
    await act(async () => {
      older.resolve(page([historyEntry('3')]));
      await older.promise;
    });
    expect(await screen.findByText('Caller 3')).toBeInTheDocument();
    expect(screen.queryByText('Caller 1')).not.toBeInTheDocument();
    expect(screen.getByText('Caller 2')).toBeInTheDocument();
  });

  it('keeps the entry and says so when the removal fails', async () => {
    const user = userEvent.setup();
    renderApp('empty-history', '#/recents', (backend) => {
      serving(page([historyEntry('1')]))(backend);
      vi.spyOn(backend, 'deleteHistoryEntry').mockRejectedValue(new Error('not_found'));
    });
    await user.click(await screen.findByRole('button', { name: 'Remove Caller 1 from history' }));
    expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't remove the entry");
    expect(screen.getByText('Caller 1')).toBeInTheDocument();
  });

  it('clears the whole history only after the confirmation', async () => {
    const user = userEvent.setup();
    let clear = vi.fn();
    renderApp('ready', '#/recents', (backend) => {
      clear = vi.spyOn(backend.actions, 'clearHistory');
    });
    await user.click(await screen.findByRole('button', { name: 'Clear history…' }));
    expect(clear).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(clear).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Clear history…' }));
    await user.click(
      within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Clear history' }),
    );
    expect(clear).toHaveBeenCalledTimes(1);
    expect(await screen.findByText('No calls yet')).toBeInTheDocument();
  });

  it('marks the history seen when the screen opens and not on other screens', async () => {
    let seen = vi.fn();
    const backend = renderApp('ready', '#/directory', (mock) => {
      seen = vi.spyOn(mock.actions, 'markHistorySeen');
    });
    expect(backend.getSnapshot().newMissedCount).toBeGreaterThan(0);
    expect(seen).not.toHaveBeenCalled();
    act(() => {
      window.location.hash = '#/recents';
    });
    await screen.findByRole('radio', { name: 'Missed' });
    expect(seen).toHaveBeenCalledTimes(1);
    expect(backend.getSnapshot().newMissedCount).toBe(0);
  });

  it('calls back through placeCall with the party of the entry', async () => {
    const user = userEvent.setup();
    let place = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      serving(
        page([
          historyEntry('1', {
            accountId: 'acc-sales-line',
            party: { name: 'Ana', number: '2001', extension: null },
          }),
        ]),
      )(backend);
      place = vi.spyOn(backend.actions, 'placeCall');
    });
    await user.click(await screen.findByRole('button', { name: 'Call Ana' }));
    expect(place).toHaveBeenCalledExactlyOnceWith('acc-sales-line', {
      name: 'Ana',
      number: '2001',
      extension: null,
    });
  });

  it('calls back from the registered account of the entry', async () => {
    const user = userEvent.setup();
    let place = vi.fn();
    let backend: MockBackend | null = null;
    renderApp('empty-history', '#/recents', (mock) => {
      serving(page([historyEntry('1', { accountId: 'acc-sales-queue' })]))(mock);
      place = vi.spyOn(mock.actions, 'placeCall');
      backend = mock;
    });
    await user.click(await screen.findByRole('button', { name: 'Call Caller 1' }));
    expect(place).toHaveBeenCalledExactlyOnceWith('acc-sales-queue', {
      name: 'Caller 1',
      number: '101',
      extension: null,
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect((backend as MockBackend | null)?.getSnapshot().calls[0]?.accountId).toBe(
      'acc-sales-queue',
    );
  });

  it('calls back from the account of the entry whatever Call from remembers', async () => {
    const user = userEvent.setup();
    window.localStorage.setItem(CALL_FROM_STORAGE_KEY, 'acc-sales-queue');
    let place = vi.fn();
    renderApp('empty-history', '#/recents', (backend) => {
      serving(page([historyEntry('1', { accountId: 'acc-sales-line' })]))(backend);
      place = vi.spyOn(backend.actions, 'placeCall');
    });
    await user.click(await screen.findByRole('button', { name: 'Call Caller 1' }));
    expect(place.mock.calls[0]?.[0]).toBe('acc-sales-line');
  });

  it.each([
    ['not registered', 'failed', 'acc-sales-line'],
    ['gone', 'empty-history', 'gone'],
  ])(
    'does not call back and says so when the account of the entry is %s',
    async (_case, scenario, accountId) => {
      const user = userEvent.setup();
      let place = vi.fn();
      renderApp(scenario, '#/recents', (backend) => {
        serving(page([historyEntry('1', { accountId })]))(backend);
        place = vi.spyOn(backend.actions, 'placeCall');
      });
      const button = await screen.findByRole('button', { name: 'Call Caller 1' });
      expect(button).toBeDisabled();
      expect(screen.getByText(/This account isn't registered/)).toBeInTheDocument();
      await user.click(button);
      expect(place).not.toHaveBeenCalled();
    },
  );

  it.each(['offline', 'no-accounts'])('does not offer a call in the %s state', async (scenario) => {
    renderApp(scenario, '#/recents');
    expect((await screen.findAllByRole('button', { name: /^Call / }))[0]).toBeDisabled();
  });
});
