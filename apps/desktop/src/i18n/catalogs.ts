import de from './de.json';
import en from './en.json';
import es from './es.json';
import fr from './fr.json';
import it from './it.json';
import ja from './ja.json';
import pl from './pl.json';
import ptBR from './pt-BR.json';
import ru from './ru.json';
import srLatn from './sr-Latn.json';
import tr from './tr.json';
import zhCN from './zh-CN.json';

export type TranslationKey = keyof typeof en;
export type Messages = Readonly<Partial<Record<TranslationKey, string>>>;

export const SUPPORTED_LOCALES = [
  'en',
  'ru',
  'sr-Latn',
  'de',
  'es',
  'fr',
  'pt-BR',
  'it',
  'pl',
  'ja',
  'zh-CN',
  'tr',
] as const;

export type Locale = (typeof SUPPORTED_LOCALES)[number];

export const CATALOGS: Readonly<Record<Locale, Messages>> = {
  en,
  ru,
  'sr-Latn': srLatn,
  de,
  es,
  fr,
  'pt-BR': ptBR,
  it,
  pl,
  ja,
  'zh-CN': zhCN,
  tr,
};

export const LOCALE_NAMES: Readonly<Record<Locale, string>> = {
  en: 'English',
  ru: 'Русский',
  'sr-Latn': 'Srpski',
  de: 'Deutsch',
  es: 'Español',
  fr: 'Français',
  'pt-BR': 'Português (Brasil)',
  it: 'Italiano',
  pl: 'Polski',
  ja: '日本語',
  'zh-CN': '简体中文',
  tr: 'Türkçe',
};

export const ENGLISH: Readonly<Record<TranslationKey, string>> = en;
