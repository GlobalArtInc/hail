import { describe, expect, it } from 'vitest';
import { displayNumber, partyLabel, partyTitle } from './party';

describe('displayNumber', () => {
  it.each([
    ['sip:201@pbx.example.org', '201'],
    ['sips:+15550142@pbx.example.org:5061', '+15550142'],
    ['SIP:ana@example.org', 'ana'],
    ['sip:pbx.example.org', 'pbx.example.org'],
    ['+15550142', '+15550142'],
    ['201', '201'],
    ['sip:+381658108951@sip.kompaas.tech', '+381658108951'],
    ['sip:@pbx.example.org', '@pbx.example.org'],
    ['sip:*72%23@pbx.example.org', '*72#'],
    ['sips:*72%23@pbx.example.org:5062', '*72#'],
  ])('shows %s as %s', (peer, shown) => {
    expect(displayNumber(peer)).toBe(shown);
  });
});

describe('party text', () => {
  const unnamed = { name: null, number: 'sip:+381658108951@sip.kompaas.tech', extension: null };
  const named = { ...unnamed, name: 'Ana Ribeiro' };

  it('labels a party by its name, or by its number without the SIP address', () => {
    expect(partyLabel(named)).toBe('Ana Ribeiro');
    expect(partyLabel(unnamed)).toBe('+381658108951');
  });

  it('keeps the whole address for the hint', () => {
    expect(partyTitle(unnamed)).toBe('sip:+381658108951@sip.kompaas.tech');
    expect(partyTitle(named)).toBe('Ana Ribeiro (sip:+381658108951@sip.kompaas.tech)');
  });
});
