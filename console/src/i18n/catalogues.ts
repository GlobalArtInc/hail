import en from './en.json';
import type { Locale } from './locale';

export type MessageKey = keyof typeof en;

export type Catalogue = Partial<Record<MessageKey, string>>;

interface CatalogueModule {
  default: Catalogue;
}

type Loader = () => Promise<CatalogueModule>;

export const LOADERS: Record<Exclude<Locale, 'en'>, Loader> = {
  ru: () => import('./ru.json'),
  'sr-Latn': () => import('./sr-Latn.json'),
  de: () => import('./de.json'),
  es: () => import('./es.json'),
  fr: () => import('./fr.json'),
  'pt-BR': () => import('./pt-BR.json'),
  it: () => import('./it.json'),
  pl: () => import('./pl.json'),
  ja: () => import('./ja.json'),
  'zh-CN': () => import('./zh-CN.json'),
  tr: () => import('./tr.json'),
};

export const catalogues: Partial<Record<Locale, Catalogue>> = { en };

export function isLoaded(locale: Locale): boolean {
  return catalogues[locale] !== undefined;
}

export async function loadCatalogue(locale: Locale): Promise<void> {
  if (isLoaded(locale) || locale === 'en') {
    return;
  }
  const loaded = await LOADERS[locale]();
  catalogues[locale] = loaded.default;
}
