import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { MockBackend } from '../backend/mock/MockBackend';

function renderApp(scenario: string, hash: string) {
  window.location.hash = hash;
  const backend = new MockBackend(scenario);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('directory listbox', () => {
  it('keeps the call button outside the option so it stays reachable', async () => {
    const user = userEvent.setup();
    renderApp('ready', '#/directory');
    await user.type(screen.getByRole('searchbox', { name: 'Search people and numbers' }), 'sales');
    const listbox = await screen.findByRole('listbox', { name: 'Directory' });
    const option = within(listbox).getAllByRole('option')[0];
    expect(option).toBeDefined();
    if (option === undefined) {
      return;
    }
    expect(within(option).queryByRole('button')).not.toBeInTheDocument();
    expect(within(listbox).getAllByRole('button', { name: /^Call / }).length).toBeGreaterThan(0);
  });

  it('moves with the arrows, jumps with Home and End, scrolls the active option into view and calls on Enter', async () => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView');
    const backend = renderApp('ready', '#/directory');
    await user.type(screen.getByRole('searchbox', { name: 'Search people and numbers' }), 'sales');
    const listbox = await screen.findByRole('listbox', { name: 'Directory' });
    const options = within(listbox).getAllByRole('option');
    listbox.focus();
    await user.keyboard('{End}');
    expect(options[options.length - 1]).toHaveAttribute('aria-selected', 'true');
    expect(listbox).toHaveAttribute('aria-activedescendant', options[options.length - 1]?.id);
    expect(scroll).toHaveBeenLastCalledWith({ block: 'nearest' });
    await user.keyboard('{Home}');
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowDown}');
    expect(options[1]).toHaveAttribute('aria-selected', 'true');
    expect(options[0]).toHaveAttribute('aria-selected', 'false');
    await user.keyboard('{ArrowUp}');
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowUp}');
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{Enter}');
    expect(backend.getSnapshot().calls).toHaveLength(1);
  });
});

describe('transfer search', () => {
  it('is a combobox that controls the matches and tracks the active option', async () => {
    const user = userEvent.setup();
    renderApp('call', '#/call');
    await user.click(screen.getByRole('button', { name: 'Transfer' }));
    const sheet = screen.getByRole('dialog');
    const field = within(sheet).getByRole('combobox', { name: 'Name or number' });
    const listbox = within(sheet).getByRole('listbox', { name: 'Matches' });
    expect(field).toHaveAttribute('aria-controls', listbox.id);
    expect(field).toHaveAttribute('aria-expanded', 'true');
    const options = within(listbox).getAllByRole('option');
    expect(field).toHaveAttribute('aria-activedescendant', options[0]?.id);
    await user.keyboard('{ArrowDown}');
    expect(field).toHaveAttribute('aria-activedescendant', options[1]?.id);
    expect(options[1]).toHaveAttribute('aria-selected', 'true');
    expect(new Set(options.map((option) => option.id)).size).toBe(options.length);
  });
});
