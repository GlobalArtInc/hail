import { describe, expect, it } from 'vitest';
import { CATALOGS, ENGLISH, SUPPORTED_LOCALES } from './catalogs';
import type { Locale, TranslationKey } from './catalogs';
import { createTranslate, formatMessage, lookupMessage } from './index';

type Translated = Exclude<Locale, 'en'>;

const TRANSLATED: readonly Translated[] = SUPPORTED_LOCALES.filter(
  (locale): locale is Translated => locale !== 'en',
);

const NOT_YET_TRANSLATED: readonly TranslationKey[] = [
  'app.about.licence_texts',
  'app.account.registering',
  'app.audio.core_failed.body',
  'app.audio.core_failed.title',
  'app.audio.default',
  'app.audio.hint_apply',
  'app.audio.loading',
  'app.audio.unavailable.body',
  'app.audio.unavailable.title',
  'app.audio.unavailable_device',
  'app.settings.accounts.core_failed.body',
  'app.settings.accounts.core_failed.title',
  'app.settings.accounts.denied.hidden',
  'app.settings.accounts.display_name',
  'app.settings.accounts.failed.body',
  'app.settings.accounts.loading',
  'app.settings.accounts.managed_hint_locked',
  'app.settings.accounts.offline',
  'app.settings.accounts.from_org_unnamed',
  'app.settings.accounts.managed_unnamed',
  'app.settings.accounts.sign_out.title_unnamed',
  'app.settings.accounts.password.keep',
  'app.settings.accounts.password.server_changed',
  'app.settings.accounts.port',
  'app.settings.accounts.port.invalid',
  'app.settings.accounts.signed_in_org',
  'app.settings.language.hint',
  'app.settings.language.label',
  'app.settings.language.not_saved',
  'app.settings.language.system',
  'app.settings.tab.language',
  'app.settings.title.language',
  'app.srtp.off',
  'app.srtp.optional',
  'app.transport.auto',
  'app.transport.tcp',
  'app.transport.udp',
  'app.directory.count',
  'app.directory.failed.body',
  'app.directory.hint.body',
  'app.directory.hint.title',
  'app.directory.limited.body',
  'app.directory.limited.body_ready',
  'app.directory.limited.title',
  'app.directory.more',
  'app.directory.source.label',
  'app.directory.unavailable.body',
  'app.directory.unavailable.body_wait',
  'app.directory.unavailable.title',
  'app.recents.declined',
  'app.recents.delete',
  'app.recents.delete.failed',
  'app.recents.error.body',
  'app.recents.error.title',
  'app.recents.loading',
  'app.recents.missed.empty.body',
  'app.recents.missed.empty.title',
  'app.recents.more',
  'app.recents.search',
  'app.recents.search.empty.body',
  'app.recents.search.empty.title',
  'app.diag.app',
  'app.diag.encryption',
  'app.diag.encryption.dtls',
  'app.diag.encryption.none',
  'app.diag.encryption.sdes',
  'app.diag.export.core_not_ready',
  'app.diag.export.exists.body',
  'app.diag.export.exists.title',
  'app.diag.export.failed.body',
  'app.diag.export.failed.title',
  'app.diag.export.hint',
  'app.diag.export.running',
  'app.diag.export.saved',
  'app.diag.export.title',
  'app.diag.export.truncated',
  'app.diag.mos.range',
  'app.diag.not_reported',
  'app.diag.packets.lost',
  'app.diag.packets.received',
  'app.diag.packets.sent',
  'app.diag.path.relay',
  'app.diag.signalling.tls',
  'app.diag.signalling.unencrypted',
  'app.diag.silent.body',
  'app.diag.silent.title',
  'app.diag.version',
  'error.command_failed.body',
  'error.command_failed.title',
  'app.revoked.body_plain',
  'app.revoked.ok',
  'app.secret_store.ephemeral.body',
  'app.secret_store.ephemeral.title',
  'app.secret_store.login_keychain.body',
  'app.secret_store.login_keychain.title',
  'app.secret_store.reason',
  'app.settings.accounts.sign_out.title_plain',
  'app.settings.accounts.signed_in_server',
  'app.settings.accounts.signed_in_unknown',
  'app.signin.choose',
  'app.signin.failure.rejected.body',
  'app.signin.failure.rejected.title',
  'app.signin.failure.timed_out.body',
  'app.signin.failure.timed_out.title',
  'app.signin.failure.unavailable.body',
  'app.signin.failure.unavailable.title',
  'app.signin.setup.signed_in_anon',
  'app.signin.unavailable.ready',
  'app.signin.unavailable.title',
  'app.signin.unavailable.wait',
  'app.signin.unreachable.body',
  'app.signin.unreachable.title',
  'app.status.registering',
  'app.call.answering',
  'app.call.card_meta',
  'app.call.ending',
  'app.call.holding',
  'app.call.lines',
  'app.call.none.body',
  'app.call.none.open_keypad',
  'app.call.none.title',
  'app.call.remote_hold',
  'app.dnd.on',
  'app.incoming.list',
  'app.keypad.link.body',
  'app.keypad.link.failed',
  'app.keypad.link.title',
  'app.transfer.blind.title',
  'app.transfer.consult.calling',
  'app.transfer.consult.label',
  'app.transfer.request.accept',
  'app.transfer.request.body',
  'app.transfer.request.label',
  'app.transfer.request.reject',
  'app.transfer.request.title',
  'app.transfer.stage.requested',
  'app.transfer.stage.ringing',
  'app.transfer.stage.succeeded',
  'app.transfer.stage.trying',
  'app.transfer.use_typed',
  'app.transfer.use_typed.hint',
  'error.command_failed.not_found',
  'error.command_failed.refused',
  'error.command_failed.unavailable',
  'error.invalid_target.body',
];

const FORMS: Record<Translated, readonly string[]> = {
  ru: ['one', 'few', 'many', 'other'],
  'sr-Latn': ['one', 'few', 'other'],
  de: ['one', 'other'],
  es: ['one', 'many', 'other'],
  fr: ['one', 'many', 'other'],
  'pt-BR': ['one', 'many', 'other'],
  it: ['one', 'many', 'other'],
  pl: ['one', 'few', 'many', 'other'],
  ja: ['other'],
  'zh-CN': ['other'],
  tr: ['one', 'other'],
};

const ENGLISH_KEYS = Object.keys(ENGLISH) as TranslationKey[];

function closing(text: string, open: number): number {
  let depth = 0;
  for (let index = open; index < text.length; index += 1) {
    const char = text.charAt(index);
    if (char === '{') {
      depth += 1;
    } else if (char === '}') {
      depth -= 1;
      if (depth === 0) {
        return index;
      }
    }
  }
  throw new Error(`Unbalanced braces in: ${text}`);
}

interface Branch {
  selector: string;
  text: string;
}

function options(body: string): Branch[] {
  const found: Branch[] = [];
  let cursor = 0;
  for (;;) {
    const open = body.indexOf('{', cursor);
    if (open === -1) {
      return found;
    }
    const close = closing(body, open);
    found.push({ selector: body.slice(cursor, open).trim(), text: body.slice(open + 1, close) });
    cursor = close + 1;
  }
}

interface Shape {
  names: string[];
  plurals: string[][];
}

function shape(template: string): Shape {
  const result: Shape = { names: [], plurals: [] };
  let cursor = 0;
  for (;;) {
    const open = template.indexOf('{', cursor);
    if (open === -1) {
      return { names: [...new Set(result.names)].sort(), plurals: result.plurals };
    }
    const close = closing(template, open);
    const inner = template.slice(open + 1, close);
    const comma = inner.indexOf(',');
    if (comma === -1) {
      result.names.push(inner.trim());
    } else {
      result.names.push(inner.slice(0, comma).trim());
      const rest = inner.slice(comma + 1);
      const branches = options(rest.slice(rest.indexOf(',') + 1));
      result.plurals.push(branches.map((branch) => branch.selector));
      for (const branch of branches) {
        const nested = shape(branch.text);
        result.names.push(...nested.names);
        result.plurals.push(...nested.plurals);
      }
    }
    cursor = close + 1;
  }
}

describe.each(TRANSLATED)('%s catalogue', (locale) => {
  const catalogue = CATALOGS[locale];

  it('has the English keys, except those listed as not yet translated, and no other key', () => {
    const keys = Object.keys(catalogue);
    const extra = keys.filter((key) => !Object.hasOwn(ENGLISH, key));
    const missing = ENGLISH_KEYS.filter(
      (key) => !keys.includes(key) && !NOT_YET_TRANSLATED.includes(key),
    );
    expect({ extra, missing }).toEqual({ extra: [], missing: [] });
  });

  it('keeps the placeholders of every English text', () => {
    const mismatched = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return text !== undefined && shape(ENGLISH[key]).names.join() !== shape(text).names.join();
    });
    expect(mismatched).toEqual([]);
  });

  it('has every plural form of the language in every plural', () => {
    const wrong = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return (
        text !== undefined &&
        shape(text).plurals.some((selectors) =>
          FORMS[locale].some((form) => !selectors.includes(form)),
        )
      );
    });
    expect(wrong).toEqual([]);
  });

  it('keeps a plural wherever the English text has one', () => {
    const lost = ENGLISH_KEYS.filter((key) => {
      const text = catalogue[key];
      return (
        text !== undefined && shape(ENGLISH[key]).plurals.length !== shape(text).plurals.length
      );
    });
    expect(lost).toEqual([]);
  });

  it('formats every message for every plural form of the language', () => {
    for (const key of ENGLISH_KEYS) {
      const text = catalogue[key];
      if (text === undefined) {
        continue;
      }
      for (const count of [0, 1, 2, 3, 5, 11, 21, 1.5, 1000000]) {
        const params = Object.fromEntries(shape(text).names.map((name) => [name, count]));
        expect(() => formatMessage(text, params, locale), key).not.toThrow();
      }
    }
  });

  it('is translated: few texts equal the English ones', () => {
    const same = ENGLISH_KEYS.filter((key) => catalogue[key] === ENGLISH[key]);
    expect(same.length).toBeLessThan(ENGLISH_KEYS.length * 0.1);
  });
});

describe('not yet translated list', () => {
  it('names only English keys that really lack a translation somewhere', () => {
    for (const key of NOT_YET_TRANSLATED) {
      expect(Object.hasOwn(ENGLISH, key), key).toBe(true);
      expect(
        TRANSLATED.some((locale) => !Object.hasOwn(CATALOGS[locale], key)),
        key,
      ).toBe(true);
    }
  });
});

describe('translation lookup', () => {
  it('uses the chosen language, then English, then the key itself', () => {
    const catalogue = { 'common.duration': '{minutes}.{seconds}' };
    const params = { minutes: '04', seconds: '12' };
    expect(lookupMessage(catalogue, 'common.duration', params, 'de')).toBe('04.12');
    expect(lookupMessage({}, 'common.duration', params, 'de')).toBe('04:12');
    expect(lookupMessage({}, 'not.a.key' as TranslationKey, params, 'de')).toBe('not.a.key');
  });

  it('formats an English fallback with English plural rules', () => {
    expect(lookupMessage({}, 'app.compact.status', { count: 21 }, 'ru')).toBe(
      '21 accounts registered',
    );
    expect(createTranslate('ru')('app.compact.status', { count: 21 })).toBe(
      '21 аккаунт зарегистрирован',
    );
  });
});
