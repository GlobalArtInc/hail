import { describe, expect, it } from 'vitest';
import { displayNumber } from './party';

describe('displayNumber', () => {
  it.each([
    ['sip:201@pbx.example.org', '201'],
    ['sips:+15550142@pbx.example.org:5061', '+15550142'],
    ['SIP:ana@example.org', 'ana'],
    ['sip:pbx.example.org', 'pbx.example.org'],
    ['+15550142', '+15550142'],
    ['201', '201'],
  ])('shows %s as %s', (peer, shown) => {
    expect(displayNumber(peer)).toBe(shown);
  });
});
