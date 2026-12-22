import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const CSS = readFileSync(join(import.meta.dirname, 'app.css'), 'utf8');

function bodyOf(selector: string): string {
  const start = CSS.indexOf(`${selector} {`);
  expect(start, `rule for ${selector}`).toBeGreaterThanOrEqual(0);
  return CSS.slice(CSS.indexOf('{', start) + 1, CSS.indexOf('\n}', start));
}

describe('keypad key press feedback', () => {
  it('fades the fill out over the fast duration and nothing else', () => {
    expect(bodyOf('.key')).toContain('transition: background-color var(--duration-fast)');
  });

  it('snaps the pressed fill on without a transition', () => {
    const active = bodyOf('.key:active');
    expect(active).toContain('background-color');
    expect(active).toContain('transition: none');
  });

  it('keeps the hover fill lighter than the pressed fill', () => {
    expect(bodyOf('.key:hover')).toContain('5%');
    expect(bodyOf('.key:active')).toContain('9%');
  });
});
