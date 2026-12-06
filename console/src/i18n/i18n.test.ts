import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import en from './en.json';
import ru from './ru.json';
import { formatMessage, placeholderNames } from './format';
import { catalogues, messages, t } from './index';
import { setLocale } from './locale';
import type { MessageKey } from './index';

const SOURCE_ROOT = resolve(process.cwd(), 'src');
const KEY_PATTERN = /^(console|common)\.[a-z0-9_]+(\.[a-z0-9_]+)*$/;

function sourceFiles(directory: string): string[] {
  return readdirSync(directory).flatMap((entry) => {
    const path = join(directory, entry);
    if (statSync(path).isDirectory()) {
      return sourceFiles(path);
    }
    return /\.(ts|tsx)$/.test(entry) && !/\.test\.(ts|tsx)$/.test(entry) && !path.includes('/test/')
      ? [path]
      : [];
  });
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

interface Finding {
  file: string;
  key: string;
  kind: 'call' | 'literal';
}

function collect(): Finding[] {
  const findings: Finding[] = [];
  for (const file of sourceFiles(SOURCE_ROOT)) {
    const visit = (node: ts.Node): void => {
      if (
        ts.isCallExpression(node) &&
        ts.isIdentifier(node.expression) &&
        node.expression.text === 't'
      ) {
        const first = node.arguments[0];
        if (first !== undefined && ts.isStringLiteralLike(first)) {
          findings.push({ file, key: first.text, kind: 'call' });
        }
      } else if (ts.isStringLiteralLike(node) && KEY_PATTERN.test(node.text)) {
        findings.push({ file, key: node.text, kind: 'literal' });
      }
      ts.forEachChild(node, visit);
    };
    visit(parse(file));
  }
  return findings;
}

describe('message formatting', () => {
  it('fills parameters', () => {
    expect(formatMessage('Hello {name}', { name: 'Ana' })).toBe('Hello Ana');
    expect(t('console.common.range', { from: 1, to: 10, total: 12 })).toBe('1–10 of 12');
  });

  it('chooses plural forms and formats the number', () => {
    const message = '{count, plural, =0 {nothing} one {# user} other {# users}}';
    expect(formatMessage(message, { count: 0 })).toBe('nothing');
    expect(formatMessage(message, { count: 1 })).toBe('1 user');
    expect(formatMessage(message, { count: 1200 })).toBe('1,200 users');
  });

  it('nests parameters inside plural branches', () => {
    expect(t('console.groups.delete.body', { members: 1, lines: 0, overrides: 2 })).toBe(
      "1 member loses no shared lines and the group's 2 policy overrides. Their own accounts and devices are not affected.",
    );
    expect(t('console.accounts.assignee.group', { count: 7 })).toBe('Group · 7 members');
  });

  it('shows the parameter name for a missing parameter and a dash for a bad number', () => {
    expect(formatMessage('Hi {name}', {})).toBe('Hi {name}');
    const message = '{count, plural, one {# user} other {# users}}';
    expect(formatMessage(message, {})).toBe('{count} users');
    expect(formatMessage(message, { count: 'many' })).toBe('— users');
    expect(t('console.users.count', {})).toBe('{count} users');
  });

  it('fails loudly on a broken catalogue entry', () => {
    expect(() => formatMessage('{n, plural, one {#}}', { n: 2 })).toThrow(/no matching option/);
    expect(() => formatMessage('{n, select, a {b}}', { n: 1 })).toThrow(/Unsupported/);
    expect(() => formatMessage('{open', {})).toThrow(/Unbalanced/);
  });

  it('formats every message with every one of its placeholders supplied', () => {
    for (const [key, message] of Object.entries(messages)) {
      const params = Object.fromEntries(placeholderNames(message).map((name) => [name, 1]));
      expect(() => formatMessage(message, params), key).not.toThrow();
    }
  });
});

describe('message catalogue', () => {
  it('only holds console and common keys, as in the mockups', () => {
    for (const key of Object.keys(en)) {
      expect(key, key).toMatch(KEY_PATTERN);
    }
  });

  it('keeps every mockup string key, with the same name', () => {
    const mockup = JSON.parse(
      readFileSync(resolve(process.cwd(), '../docs/design/mockups/strings.en.json'), 'utf8'),
    ) as Record<string, string>;
    const wanted = Object.keys(mockup).filter((key) => /^(console|common)\./.test(key));
    expect(wanted.length).toBeGreaterThan(400);
    expect(wanted.filter((key) => !(key in en))).toEqual([]);
  });

  it('has no empty text and no text that ends in a stray space', () => {
    for (const [key, message] of Object.entries(messages)) {
      expect(message.trim(), key).toBe(message);
      expect(message, key).not.toBe('');
    }
  });
});

describe('message keys in the sources', () => {
  const findings = collect();

  it('passes every literal t() call a key that exists', () => {
    const calls = findings.filter((finding) => finding.kind === 'call');
    expect(calls.length).toBeGreaterThan(150);
    expect(
      calls
        .filter((finding) => !(finding.key in en))
        .map((finding) => `${finding.file}: ${finding.key}`),
    ).toEqual([]);
  });

  it('references only existing keys wherever a key-like literal appears', () => {
    expect(
      findings
        .filter((finding) => !(finding.key in en))
        .map((finding) => `${finding.file}: ${finding.key}`),
    ).toEqual([]);
  });

  it('ships no key that is neither used nor taken from the mockups', () => {
    const mockup = JSON.parse(
      readFileSync(resolve(process.cwd(), '../docs/design/mockups/strings.en.json'), 'utf8'),
    ) as Record<string, string>;
    const used = new Set(findings.map((finding) => finding.key));
    const orphans = (Object.keys(en) as MessageKey[]).filter(
      (key) => !used.has(key) && !(key in mockup),
    );
    expect(orphans).toEqual([]);
  });
});

describe('Russian catalogue', () => {
  const enKeys = Object.keys(en).sort();

  it('has exactly the keys of the English catalogue', () => {
    expect(Object.keys(ru).sort()).toEqual(enKeys);
  });

  it('uses the same placeholders as the English text for every key', () => {
    const mismatched = enKeys.filter((key) => {
      const english = [...placeholderNames(en[key as MessageKey])].sort();
      const russian = [...placeholderNames(ru[key as MessageKey])].sort();
      return english.join() !== russian.join();
    });
    expect(mismatched).toEqual([]);
  });

  it('is translated: no text equals the English one except names and units', () => {
    const same = enKeys.filter((key) => en[key as MessageKey] === ru[key as MessageKey]);
    expect(same.length).toBeLessThan(30);
    expect(ru['console.users.title']).not.toBe(en['console.users.title']);
  });

  it('formats every message with its placeholders supplied, for every plural form', () => {
    setLocale('ru');
    for (const [key, message] of Object.entries(catalogues.ru)) {
      for (const count of [0, 1, 2, 5, 21, 1.5]) {
        const params = Object.fromEntries(placeholderNames(message).map((name) => [name, count]));
        expect(() => formatMessage(message, params), key).not.toThrow();
      }
    }
  });

  it('chooses Russian plural forms and switches back with the locale', () => {
    setLocale('ru');
    expect(t('console.users.count', { count: 1 })).toBe('1 пользователь');
    expect(t('console.users.count', { count: 3 })).toBe('3 пользователя');
    expect(t('console.users.count', { count: 12 })).toBe('12 пользователей');
    expect(t('console.users.count', { count: 22 })).toBe('22 пользователя');
    setLocale('en');
    expect(t('console.users.count', { count: 3 })).toBe('3 users');
  });
});
