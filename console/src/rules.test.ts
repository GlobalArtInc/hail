import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

const ROOT = resolve(process.cwd());

function walk(directory: string): string[] {
  return readdirSync(directory).flatMap((entry) => {
    if (entry === 'node_modules' || entry === 'dist') {
      return [];
    }
    const path = join(directory, entry);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

const FILES = walk(ROOT).filter((path) => !path.endsWith('pnpm-lock.yaml'));
const SOURCES = FILES.filter((path) => /\.(ts|tsx|js|mjs)$/.test(path));
const STYLES = FILES.filter((path) => path.endsWith('.css'));

function commentsIn(path: string): number[] {
  const text = readFileSync(path, 'utf8');
  const file = ts.createSourceFile(
    path,
    text,
    ts.ScriptTarget.ES2023,
    true,
    path.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
  const lines: number[] = [];
  const visit = (node: ts.Node): void => {
    for (const child of node.getChildren(file)) {
      for (const range of ts.getLeadingCommentRanges(text, child.getFullStart()) ?? []) {
        lines.push(file.getLineAndCharacterOfPosition(range.pos).line + 1);
      }
      visit(child);
    }
  };
  visit(file);
  return lines;
}

describe('owner rules for the console sources', () => {
  it('has no comments in TypeScript, TSX or JavaScript', () => {
    const offenders = SOURCES.flatMap((path) =>
      commentsIn(path).map((line) => `${path.slice(ROOT.length + 1)}:${String(line)}`),
    );
    expect(offenders).toEqual([]);
  });

  it('has no comments in CSS', () => {
    const offenders = STYLES.filter((path) => readFileSync(path, 'utf8').includes('/*')).map(
      (path) => path.slice(ROOT.length + 1),
    );
    expect(offenders).toEqual([]);
  });

  it('sets no literal font size outside tokens.css and keeps text tokens at 14 px or more', () => {
    const offenders = STYLES.filter((path) => !path.endsWith('tokens.css')).flatMap((path) =>
      readFileSync(path, 'utf8')
        .split('\n')
        .map((line, index) => ({ line, number: index + 1 }))
        .filter(({ line }) => /font-size:\s*[0-9.]+(px|rem|em|pt)/.test(line))
        .map(({ number }) => `${path.slice(ROOT.length + 1)}:${String(number)}`),
    );
    expect(offenders).toEqual([]);
    const tokens = readFileSync(join(ROOT, 'src/design/tokens.css'), 'utf8');
    const data = Number(/--text-data:\s*(\d+)px/.exec(tokens)?.[1]);
    const body = Number(/--text-body:\s*(\d+)px/.exec(tokens)?.[1]);
    expect(data).toBeGreaterThanOrEqual(14);
    expect(body).toBeGreaterThanOrEqual(15);
  });

  it('loads nothing from the network: no external URL, font or CDN in sources, styles or the page', () => {
    const files = [
      ...SOURCES.filter((path) => !/\.test\.tsx?$/.test(path)),
      ...STYLES,
      join(ROOT, 'index.html'),
    ];
    const offenders = files.filter((path) =>
      /https?:\/\/|@import\s+url|\/\/cdn\./.test(readFileSync(path, 'utf8')),
    );
    expect(offenders.map((path) => path.slice(ROOT.length + 1))).toEqual([]);
  });

  it('stays inside a strict CSP: no eval, no string timers, no raw HTML, no inline script or style', () => {
    const forbidden =
      /\beval\s*\(|new\s+Function\b|dangerouslySetInnerHTML|\.innerHTML\b|insertAdjacentHTML|document\.write|javascript:|set(Timeout|Interval)\(\s*['"`]|style=\{/;
    const offenders = SOURCES.filter(
      (path) => path.startsWith(join(ROOT, 'src')) && !/\.test\.tsx?$/.test(path),
    ).filter((path) => forbidden.test(readFileSync(path, 'utf8')));
    expect(offenders.map((path) => path.slice(ROOT.length + 1))).toEqual([]);
    const page = readFileSync(join(ROOT, 'index.html'), 'utf8');
    expect(page).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>/);
    expect(page).not.toMatch(/<style\b|\sstyle=|\son[a-z]+=/);
  });

  it('writes only the theme and the language to browser storage', () => {
    const writers = SOURCES.filter(
      (path) =>
        path.startsWith(join(ROOT, 'src')) &&
        !/\.test\.tsx?$/.test(path) &&
        !path.includes('/test/') &&
        !path.includes('/mock/') &&
        !path.endsWith('mockControls.ts'),
    )
      .filter((path) => /(local|session)Storage\s*\.\s*setItem/.test(readFileSync(path, 'utf8')))
      .map((path) => path.slice(ROOT.length + 1))
      .sort();
    expect(writers).toEqual(['src/app/LocaleProvider.tsx', 'src/app/ThemeProvider.tsx']);
  });

  it('declares only system fonts', () => {
    const tokens = readFileSync(join(ROOT, 'src/design/tokens.css'), 'utf8');
    expect(tokens).not.toMatch(/@font-face/);
    expect(tokens).toMatch(/--font-sans:\s*system-ui/);
  });

  it('offers light and dark themes through prefers-color-scheme and a switch', () => {
    const tokens = readFileSync(join(ROOT, 'src/design/tokens.css'), 'utf8');
    expect(tokens).toContain('color-scheme: light dark');
    expect(tokens).toMatch(/:root\[data-theme=["']dark["']\]/);
    expect(tokens).toMatch(/:root\[data-theme=["']light["']\]/);
  });

  it('turns tables into cards below 720 px and the sidebar into a drawer below 1024 px', () => {
    const console = readFileSync(join(ROOT, 'src/design/console.css'), 'utf8');
    expect(console).toMatch(
      /@media \(max-width: 720px\)[\s\S]*\.table-cards thead\s*\{\s*display: none;/,
    );
    expect(console).toMatch(/@media \(max-width: 1023px\)[\s\S]*translate:\s*-105% 0;/);
    expect(console).toMatch(/data-nav=["']open["']/);
  });

  it('keeps a visible focus ring and reduced motion support', () => {
    const components = readFileSync(join(ROOT, 'src/design/components.css'), 'utf8');
    const tokens = readFileSync(join(ROOT, 'src/design/tokens.css'), 'utf8');
    expect(components).toMatch(
      /:focus-visible \{\s*outline: var\(--focus-width\) solid var\(--color-focus\)/,
    );
    expect(tokens).toContain('prefers-reduced-motion: reduce');
  });

  it('writes no literal user-facing strings in JSX text or text attributes', () => {
    const offenders: string[] = [];
    const TEXT_ATTRIBUTES = new Set(['title', 'placeholder', 'aria-label', 'alt', 'label']);
    for (const path of SOURCES.filter(
      (item) => item.endsWith('.tsx') && !item.endsWith('.test.tsx') && !item.includes('/test/'),
    )) {
      const text = readFileSync(path, 'utf8');
      const file = ts.createSourceFile(path, text, ts.ScriptTarget.ES2023, true, ts.ScriptKind.TSX);
      const visit = (node: ts.Node): void => {
        if (ts.isJsxText(node) && /[A-Za-z]{2,}/.test(node.text)) {
          offenders.push(
            `${path.slice(ROOT.length + 1)}:${String(file.getLineAndCharacterOfPosition(node.pos).line + 1)} ${node.text.trim()}`,
          );
        }
        if (
          ts.isJsxAttribute(node) &&
          TEXT_ATTRIBUTES.has(node.name.getText(file)) &&
          node.initializer !== undefined &&
          ts.isStringLiteral(node.initializer) &&
          /[A-Za-z]{2,}/.test(node.initializer.text) &&
          !/^(sip:|sha256:)/.test(node.initializer.text)
        ) {
          offenders.push(
            `${path.slice(ROOT.length + 1)}:${String(file.getLineAndCharacterOfPosition(node.pos).line + 1)} ${node.getText(file)}`,
          );
        }
        ts.forEachChild(node, visit);
      };
      visit(file);
    }
    expect(offenders).toEqual([]);
  });
});
