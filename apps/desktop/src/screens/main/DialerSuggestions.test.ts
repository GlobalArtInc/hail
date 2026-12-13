import { describe, expect, it } from 'vitest';
import { historyEntry } from '../../test/lookupHarness';
import { uniqueRecent } from './DialerSuggestions';

describe('uniqueRecent', () => {
  it('keeps the first of two entries that show the same number', () => {
    const first = historyEntry('1', {
      party: { name: null, number: 'sip:*72%23@pbx.example.org', extension: null },
    });
    const second = historyEntry('2', {
      party: { name: null, number: 'sip:*72%23@pbx.example.org:5062', extension: null },
    });
    const other = historyEntry('3');
    expect(uniqueRecent([first, second, other]).map((entry) => entry.id)).toEqual(['1', '3']);
  });
});
