import { describe, expect, it } from 'vitest';
import { SALES_LINE_ID } from './fixtures';
import { MockBackend } from './MockBackend';
import { dialable } from './dial';

function party(number: string) {
  return { name: null, number, extension: null };
}

describe('mock dialling rules', () => {
  it.each([
    '5551234',
    '+1 (555) 014-2',
    '*21',
    'sip:ana@example.org',
    'sips:2001@pbx.example.com:5061',
  ])('accepts %s', (number) => {
    expect(dialable(party(number))).toBe(true);
  });

  it.each(['', '  ', '12#', 'abc', 'sip:@example.org', 'tel:123', '1'.repeat(33)])(
    'refuses %j',
    (number) => {
      expect(dialable(party(number))).toBe(false);
    },
  );

  it('reports an invalid target instead of starting a call', () => {
    const backend = new MockBackend('ready');
    backend.actions.placeCall(SALES_LINE_ID, party('12#'));
    expect(backend.getSnapshot().calls).toHaveLength(0);
    expect(backend.getSnapshot().error).toEqual({ code: 'invalid-target', detail: null });
  });

  it('dials the target of an accepted transfer request and forgets a declined one', () => {
    const declined = new MockBackend('call-transfer-request');
    declined.actions.rejectTransferRequest('transfer-1');
    expect(declined.getSnapshot().calls).toHaveLength(1);
    expect(declined.getSnapshot().calls[0]?.transferRequest).toBeNull();
    const accepted = new MockBackend('call-transfer-request');
    accepted.actions.acceptTransferRequest('transfer-1');
    const calls = accepted.getSnapshot().calls;
    expect(calls).toHaveLength(2);
    expect(calls[0]?.transferRequest).toBeNull();
    expect(calls[1]?.party.number).toBe('sip:4410@pbx.example.com');
  });
});
