import { catalogues } from './catalogues';
import type { MessageKey } from './catalogues';
import en from './en.json';
import { formatMessage } from './format';
import type { MessageParams } from './format';
import { getLocale } from './locale';
import type { Locale } from './locale';

export type { MessageKey, MessageParams, Locale };
export { catalogues, isLoaded, loadCatalogue } from './catalogues';
export { LOCALES, LOCALE_NAMES, getLocale, setLocale } from './locale';

export const messages: Record<MessageKey, string> = en;

export function t(key: MessageKey, params?: MessageParams): string {
  const locale = getLocale();
  const catalogue = catalogues[locale];
  if (catalogue !== undefined && Object.hasOwn(catalogue, key)) {
    const text = catalogue[key];
    if (text !== undefined) {
      return formatMessage(text, params, locale);
    }
  }
  return Object.hasOwn(en, key) ? formatMessage(en[key], params, 'en') : key;
}
