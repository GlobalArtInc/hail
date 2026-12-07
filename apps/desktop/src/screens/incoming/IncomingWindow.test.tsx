import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { HELENA, SALES_LINE_ID } from '../../backend/mock/fixtures';
import { open, ringing, snapshotWith, talking } from '../../test/callHarness';

const FIRST = ringing('7', {
  party: { name: null, number: 'sip:201@pbx.example.org', extension: null },
});
const SECOND = ringing('8', { party: HELENA, accountId: SALES_LINE_ID, accountLabel: 'Office' });

function openWindow(incoming = [FIRST], calls = snapshotWith([]).calls) {
  return open(snapshotWith(calls, { incoming }), '#/incoming');
}

describe('incoming call window', () => {
  it('shows who calls and on which account with the two answers', () => {
    openWindow([SECOND]);
    const card = screen.getByRole('alertdialog', { name: 'Helena Weiss' });
    expect(card).toHaveTextContent('Incoming call to Office');
    expect(within(card).getByRole('button', { name: 'Answer' })).toBeEnabled();
    expect(within(card).getByRole('button', { name: 'Decline' })).toBeEnabled();
  });

  it('shows the number of a caller that is not in the directory without the SIP address', () => {
    openWindow();
    const card = screen.getByRole('alertdialog', { name: '201' });
    expect(card).toHaveTextContent('Not in your directory');
    expect(card).not.toHaveTextContent('pbx.example.org');
  });

  it('lists several calls and answers or declines the one chosen', async () => {
    const user = userEvent.setup();
    const backend = openWindow([FIRST, SECOND]);
    expect(screen.getAllByRole('alertdialog')).toHaveLength(2);
    await user.click(
      within(screen.getByRole('alertdialog', { name: 'Helena Weiss' })).getByRole('button', {
        name: 'Answer',
      }),
    );
    await user.click(
      within(screen.getByRole('alertdialog', { name: '201' })).getByRole('button', {
        name: 'Decline',
      }),
    );
    expect(backend.call('answer')).toHaveBeenCalledExactlyOnceWith('8');
    expect(backend.call('decline')).toHaveBeenCalledExactlyOnceWith('7');
  });

  it('offers to hold the first call when the core says another call is waiting', () => {
    openWindow([{ ...FIRST, waiting: true }]);
    expect(screen.getByRole('button', { name: 'Hold and answer' })).toBeInTheDocument();
  });

  it('offers to hold the active call in the main window too', () => {
    openWindow([FIRST], [talking('4')]);
    expect(screen.getByRole('button', { name: 'Hold and answer' })).toBeInTheDocument();
  });

  it('answers once on a double click and declines once on a double click', async () => {
    const user = userEvent.setup();
    const backend = openWindow([FIRST, SECOND]);
    await user.dblClick(
      within(screen.getByRole('alertdialog', { name: 'Helena Weiss' })).getByRole('button', {
        name: 'Answer',
      }),
    );
    await user.dblClick(
      within(screen.getByRole('alertdialog', { name: '201' })).getByRole('button', {
        name: 'Decline',
      }),
    );
    expect(backend.call('answer')).toHaveBeenCalledTimes(1);
    expect(backend.call('decline')).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['answered on another device', [] as const],
    ['cancelled by the caller', [] as const],
  ])('closes the card when the call was %s', (_name, left) => {
    const backend = openWindow([FIRST, SECOND]);
    backend.show({ incoming: [SECOND] });
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1);
    backend.show({ incoming: left });
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Answer' })).not.toBeInTheDocument();
  });

  it('does not take the keyboard focus when a call appears or another one follows', () => {
    const backend = openWindow([]);
    expect(document.body).toHaveFocus();
    backend.show({ incoming: [FIRST] });
    expect(document.body).toHaveFocus();
    backend.show({ incoming: [FIRST, SECOND] });
    expect(document.body).toHaveFocus();
  });

  it('keeps the focus on the button the user reached when another call comes in', async () => {
    const user = userEvent.setup();
    const backend = openWindow([FIRST]);
    await user.tab();
    const focused = document.activeElement;
    expect(focused).toHaveTextContent('Decline');
    backend.show({ incoming: [FIRST, SECOND] });
    expect(document.activeElement).toBe(focused);
  });

  it('shows a refused answer in the error banner and lets the user try again', async () => {
    const user = userEvent.setup();
    const backend = openWindow([FIRST]);
    await user.click(screen.getByRole('button', { name: 'Answer' }));
    expect(screen.getByRole('button', { name: 'Answer' })).toBeDisabled();
    backend.show({ error: { code: 'command-failed', detail: 'not_found' } });
    expect(screen.getByRole('alert')).toHaveTextContent('That call or transfer has already ended.');
    expect(screen.getByRole('button', { name: 'Answer' })).toBeEnabled();
  });

  it.each([
    ['before the list empties', true],
    ['after the list emptied', false],
  ])(
    'drops a refusal that came %s so the next call opens without it',
    async (_name, errorFirst) => {
      const user = userEvent.setup();
      const backend = openWindow([FIRST]);
      await user.click(screen.getByRole('button', { name: 'Decline' }));
      const refusal = { error: { code: 'command-failed', detail: 'not_found' } } as const;
      backend.show(errorFirst ? refusal : { incoming: [] });
      backend.show(errorFirst ? { incoming: [] } : refusal);
      expect(backend.call('dismissError')).toHaveBeenCalledTimes(1);
    },
  );

  it('keeps a refusal while a call is still listed', async () => {
    const user = userEvent.setup();
    const backend = openWindow([FIRST, SECOND]);
    await user.click(
      within(screen.getByRole('alertdialog', { name: '201' })).getByRole('button', {
        name: 'Decline',
      }),
    );
    backend.show({
      incoming: [SECOND],
      error: { code: 'command-failed', detail: 'not_found' },
    });
    expect(screen.getByRole('alert')).toHaveTextContent('That call or transfer has already ended.');
    expect(backend.call('dismissError')).not.toHaveBeenCalled();
  });
});
