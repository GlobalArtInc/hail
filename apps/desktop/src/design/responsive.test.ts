import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const CSS = readFileSync(join(import.meta.dirname, 'responsive.css'), 'utf8');

function bodyOf(selector: string): string {
  const start = CSS.indexOf(`${selector} {`);
  expect(start, `rule for ${selector}`).toBeGreaterThanOrEqual(0);
  return CSS.slice(CSS.indexOf('{', start) + 1, CSS.indexOf('}', start));
}

function containerBody(query: string): string {
  const start = CSS.indexOf(`@container ${query} {`);
  expect(start, `container query ${query}`).toBeGreaterThanOrEqual(0);
  let depth = 0;
  for (let index = CSS.indexOf('{', start); index < CSS.length; index += 1) {
    depth += CSS.charAt(index) === '{' ? 1 : CSS.charAt(index) === '}' ? -1 : 0;
    if (depth === 0) {
      return CSS.slice(CSS.indexOf('{', start) + 1, index);
    }
  }
  return '';
}

describe('responsive layout rules', () => {
  it('truncates every list row text with an ellipsis inside a shrinkable box', () => {
    const rule = bodyOf(
      '.person strong,\n.person-main > div > span,\n.rec strong,\n.rec > div > span,\n.line-card strong,\n.line-card > div > span,\n.consult-bar strong,\n.consult-bar > div > span',
    );
    expect(rule).toContain('min-width: 0');
    expect(rule).toContain('overflow: hidden');
    expect(rule).toContain('text-overflow: ellipsis');
    expect(rule).toContain('white-space: nowrap');
  });

  it('lets the grid tracks of a row shrink below the width of their text', () => {
    expect(bodyOf('.person-main > div,\n.rec > div:not(.row)')).toContain(
      'grid-template-columns: minmax(0, 1fr)',
    );
  });

  it('keeps at least 280px for the dialer column and a fixed keypad column', () => {
    expect(bodyOf('.dial')).toContain('grid-template-columns: minmax(280px, 1fr) 280px');
  });

  it('puts the keypad under the number when the pane is narrower than both columns', () => {
    const narrow = containerBody('pane (max-width: 659px)');
    expect(narrow).toMatch(/\.dial \{[^}]*grid-template-columns: minmax\(0, 1fr\)/);
    expect(bodyOf('.pane')).toContain('container-type: inline-size');
  });

  it('lifts the keypad above the suggestions in the narrow pane', () => {
    const narrow = containerBody('pane (max-width: 659px)');
    expect(narrow).toMatch(/\.dial-left \{\s*display: contents;/);
    expect(narrow).toMatch(/\.dial > :last-child \{[^}]*order: 1;/);
    expect(narrow).toMatch(/\.dial \.suggest \{\s*order: 2;/);
  });

  it('never sets the number field below the minimum data size', () => {
    for (const query of ['dial-number (max-width: 359px)', 'dial-number (max-width: 299px)']) {
      expect(containerBody(query)).toMatch(/font-size: var\(--text-title-[12]\)/);
    }
  });
});
