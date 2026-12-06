import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const MIN_TEXT_PX = 14;

describe('type scale', () => {
  const css = readFileSync(resolve(process.cwd(), 'src/design/tokens.css'), 'utf8');
  const sizes = [...css.matchAll(/--text-[a-z0-9-]+:\s*(\d+(?:\.\d+)?)px/g)].map((match) =>
    Number(match[1]),
  );

  it('declares text sizes in pixels', () => {
    expect(sizes.length).toBeGreaterThanOrEqual(8);
  });

  it('never goes below 14px, even for counters', () => {
    expect(sizes.filter((size) => size < MIN_TEXT_PX)).toEqual([]);
  });

  it('leaves no literal font size in the stylesheets', () => {
    for (const name of ['app', 'components', 'console', 'devpanel', 'index']) {
      const text = readFileSync(resolve(process.cwd(), `src/design/${name}.css`), 'utf8');
      expect(text, name).not.toMatch(/font-size:\s*\d/);
    }
  });
});
