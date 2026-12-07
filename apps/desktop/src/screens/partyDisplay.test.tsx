import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../test/lookupHarness';

const RAW = 'sip:+381658108951@sip.kompaas.tech';
const LONG_NAME = 'Aleksandrina Konstantinopoulou-Wellington';
const LONG_FULL = `${LONG_NAME} (sip:+381658108952@sip.kompaas.tech)`;

function noRawAddress(element: HTMLElement) {
  expect(element.textContent).not.toMatch(/sip:/);
}

describe('party text on the dialer', () => {
  it('shows the number of a recent call without the SIP address and keeps it in the hint', () => {
    renderApp('long-text', '#/keypad');
    const list = screen.getByRole('listbox', { name: 'Recent' });
    noRawAddress(list);
    const row = within(list).getAllByRole('option')[0];
    expect(row).toHaveTextContent('+381658108951');
    expect(screen.getByTitle(RAW)).toContainElement(within(list).getByText('+381658108951'));
    expect(screen.getByTitle(LONG_FULL)).toHaveTextContent(LONG_NAME);
  });

  it('names the call button after the number, not the address', () => {
    renderApp('long-text', '#/keypad');
    expect(screen.getAllByRole('button', { name: 'Call +381658108951' }).length).toBeGreaterThan(0);
  });
});

describe('party text in the history', () => {
  it('shows the number without the SIP address, with the name first and the number second', async () => {
    renderApp('long-text', '#/recents');
    const rows = await screen.findAllByRole('listitem');
    for (const row of rows) {
      noRawAddress(row);
    }
    expect(rows[0]).toHaveTextContent('+381658108951');
    expect(rows[1]).toHaveTextContent(LONG_NAME);
    expect(rows[1]).toHaveTextContent('+381658108952');
    expect(within(rows[0]!).getByTitle(RAW)).toBeInTheDocument();
    expect(within(rows[1]!).getByTitle(LONG_FULL)).toBeInTheDocument();
  });
});

describe('party text on the call screens', () => {
  it('shows the number on the line cards and in the call heading, with the address in the hint', () => {
    renderApp('call-long', '#/call');
    const heading = screen.getByRole('heading', { level: 2, name: '+381658108951' });
    expect(heading).toHaveAttribute('title', RAW);
    const lines = screen.getByRole('list', { name: 'Calls' });
    noRawAddress(lines);
    expect(within(lines).getByTitle(RAW)).toHaveTextContent('+381658108951');
    expect(within(lines).getByTitle(LONG_FULL)).toHaveTextContent(LONG_NAME);
  });

  it('shows the caller of an incoming call by number, with the address in the hint', () => {
    renderApp('incoming-long', '#/incoming');
    const card = screen.getByRole('alertdialog', { name: '+381658108951' });
    noRawAddress(card);
    expect(within(card).getByRole('heading', { level: 2 })).toHaveAttribute('title', RAW);
    const named = screen.getByRole('alertdialog', { name: LONG_NAME });
    expect(named).toHaveTextContent('+381658108952');
    expect(within(named).getByRole('heading', { level: 2 })).toHaveAttribute('title', LONG_FULL);
  });
});
