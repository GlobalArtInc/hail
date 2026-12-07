import { describe, expect, it } from 'vitest';
import { directoryQueryReady, normaliseQuery, sourceHost } from './query';

describe('query text', () => {
  it('trims, collapses white space and turns control characters into spaces', () => {
    expect(normaliseQuery('  priya \t\n  nair\u0007x ')).toBe('priya nair x');
    expect(normaliseQuery('\u0000\u0001')).toBe('');
  });

  it('counts characters, not code units, against the directory minimum', () => {
    expect(directoryQueryReady('a')).toBe(false);
    expect(directoryQueryReady('ab')).toBe(true);
    expect(directoryQueryReady('😀')).toBe(false);
    expect(directoryQueryReady('😀😀')).toBe(true);
  });

  it('shows the host of an issuer and the text of anything else', () => {
    expect(sourceHost('https://hail.example.org')).toBe('hail.example.org');
    expect(sourceHost('hail.example.org')).toBe('hail.example.org');
    expect(sourceHost(null)).toBeNull();
  });
});
