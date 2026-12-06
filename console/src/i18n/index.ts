import en from './en.json';
import { formatMessage } from './format';
import type { MessageParams } from './format';
import { getLocale } from './locale';
import type { Locale } from './locale';
import ru from './ru.json';

export type MessageKey = keyof typeof en;
export type { MessageParams };
export type { Locale };
export { LOCALES, getLocale, setLocale } from './locale';

export const messages: Record<MessageKey, string> = en;

export const catalogues: Record<Locale, Record<MessageKey, string>> = { en, ru };

export function t(key: MessageKey, params?: MessageParams): string {
  const catalogue = catalogues[getLocale()];
  return Object.hasOwn(catalogue, key) ? formatMessage(catalogue[key], params) : key;
}
