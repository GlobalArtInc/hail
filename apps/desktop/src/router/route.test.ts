import { describe, expect, it } from 'vitest';
import { DEFAULT_ROUTE, parseRoute } from './route';

describe('parseRoute', () => {
  it('resolves the menu bar preview only when dev routes are enabled', () => {
    expect(parseRoute('#/dev/menubar', true)).toBe('menubar');
    expect(parseRoute('#/dev/menubar', false)).toBe(DEFAULT_ROUTE);
  });

  it('resolves product routes either way and falls back for unknown paths', () => {
    expect(parseRoute('#/settings/audio', false)).toBe('settings-audio');
    expect(parseRoute('#/settings/language', false)).toBe('settings-language');
    expect(parseRoute('#/nowhere', true)).toBe(DEFAULT_ROUTE);
  });
});
