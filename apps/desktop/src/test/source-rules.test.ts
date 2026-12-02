import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import en from '../i18n/en.json';
import devEn from '../screens/devtools/en.json';

const SRC = join(import.meta.dirname, '..');
const KEYS: ReadonlySet<string> = new Set([...Object.keys(en), ...Object.keys(devEn)]);
const KEY_SHAPE = /^(app|common|error|devtools)\.[a-z][a-z0-9_.-]*$/;
const TEXT_ATTRIBUTES: ReadonlySet<string> = new Set([
  'aria-label',
  'aria-description',
  'aria-placeholder',
  'aria-roledescription',
  'title',
  'placeholder',
  'alt',
  'label',
]);
const NON_LINGUISTIC = /^([\s\p{P}\p{S}\p{N}]|⌘[A-Z0-9,])*$/u;

function walk(directory: string): readonly string[] {
  return readdirSync(directory).flatMap((name) => {
    const path = join(directory, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

function productSources(): readonly string[] {
  return walk(SRC).filter(
    (path) =>
      /\.(ts|tsx)$/.test(path) &&
      !/\.test\.(ts|tsx)$/.test(path) &&
      !path.endsWith('.d.ts') &&
      !path.includes(`${SRC}/test/`),
  );
}

function parse(path: string): ts.SourceFile {
  return ts.createSourceFile(
    path,
    readFileSync(path, 'utf8'),
    ts.ScriptTarget.ES2023,
    true,
    path.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
}

function visit(node: ts.Node, callback: (node: ts.Node) => void): void {
  callback(node);
  ts.forEachChild(node, (child) => {
    visit(child, callback);
  });
}

function where(file: ts.SourceFile, node: ts.Node): string {
  const { line } = file.getLineAndCharacterOfPosition(node.getStart());
  return `${relative(SRC, file.fileName)}:${String(line + 1)}`;
}

describe('source rules', () => {
  it('has no comments in any TypeScript or CSS file', () => {
    const offenders: string[] = [];
    for (const path of walk(SRC).filter((entry) => /\.(ts|tsx|css)$/.test(entry))) {
      const text = readFileSync(path, 'utf8');
      if (path.endsWith('.css')) {
        if (text.includes('/*')) {
          offenders.push(relative(SRC, path));
        }
        continue;
      }
      const scanner = ts.createScanner(
        ts.ScriptTarget.ES2023,
        false,
        path.endsWith('.tsx') ? ts.LanguageVariant.JSX : ts.LanguageVariant.Standard,
        text,
      );
      for (
        let kind = scanner.scan();
        kind !== ts.SyntaxKind.EndOfFileToken;
        kind = scanner.scan()
      ) {
        if (
          kind === ts.SyntaxKind.SingleLineCommentTrivia ||
          kind === ts.SyntaxKind.MultiLineCommentTrivia
        ) {
          offenders.push(relative(SRC, path));
          break;
        }
      }
    }
    expect(offenders).toEqual([]);
  });

  it('references only existing i18n keys in t() calls', () => {
    const missing: string[] = [];
    let checked = 0;
    for (const path of productSources()) {
      const file = parse(path);
      visit(file, (node) => {
        if (
          ts.isCallExpression(node) &&
          ts.isIdentifier(node.expression) &&
          (node.expression.text === 't' || node.expression.text === 'dt')
        ) {
          const [first] = node.arguments;
          if (first !== undefined && ts.isStringLiteralLike(first)) {
            checked += 1;
            if (!KEYS.has(first.text)) {
              missing.push(`${where(file, node)} ${first.text}`);
            }
          }
        }
        if (ts.isStringLiteralLike(node) && KEY_SHAPE.test(node.text) && !KEYS.has(node.text)) {
          missing.push(`${where(file, node)} ${node.text}`);
        }
      });
    }
    expect(checked).toBeGreaterThan(100);
    expect(missing).toEqual([]);
  });

  it('keeps user-visible strings out of attributes and expression children', () => {
    const offenders: string[] = [];
    for (const path of productSources().filter((entry) => entry.endsWith('.tsx'))) {
      const file = parse(path);
      visit(file, (node) => {
        if (
          ts.isJsxAttribute(node) &&
          ts.isIdentifier(node.name) &&
          TEXT_ATTRIBUTES.has(node.name.text) &&
          node.initializer !== undefined &&
          ts.isStringLiteral(node.initializer)
        ) {
          offenders.push(`${where(file, node)} ${node.name.text}`);
        }
        if (
          ts.isJsxExpression(node) &&
          node.expression !== undefined &&
          ts.isStringLiteralLike(node.expression) &&
          (ts.isJsxElement(node.parent) || ts.isJsxFragment(node.parent)) &&
          !NON_LINGUISTIC.test(node.expression.text)
        ) {
          offenders.push(`${where(file, node)} "${node.expression.text}"`);
        }
      });
    }
    expect(offenders).toEqual([]);
  });

  it('keeps literal font sizes inside tokens.css', () => {
    const offenders = walk(join(SRC, 'design'))
      .filter((path) => path.endsWith('.css') && !path.endsWith('tokens.css'))
      .filter((path) => /font-size:\s*\d/.test(readFileSync(path, 'utf8')));
    expect(offenders).toEqual([]);
  });

  it('never loads anything from the network', () => {
    const offenders = walk(SRC)
      .filter((path) => /\.(ts|tsx|css)$/.test(path) && !/\.test\.(ts|tsx)$/.test(path))
      .filter((path) => /https?:\/\//.test(readFileSync(path, 'utf8')));
    expect(offenders.map((path) => relative(SRC, path))).toEqual([]);
  });
});
