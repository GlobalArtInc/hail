import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { open, snapshotWith } from '../test/callHarness';

describe('do not disturb toggle', () => {
  it('switches once on a double click', async () => {
    const user = userEvent.setup();
    const backend = open(snapshotWith([]), '#/keypad');
    await user.dblClick(screen.getByRole('button', { name: 'Do Not Disturb' }));
    expect(backend.call('setDoNotDisturb')).toHaveBeenCalledExactlyOnceWith(true);
  });
});
