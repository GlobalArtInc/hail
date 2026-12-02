import { useMemo } from 'react';
import { formatMessage } from '../../i18n';
import type { TranslateParams } from '../../i18n';
import { useLocale } from '../../i18n/react';
import messages from './en.json';

export type DevKey = keyof typeof messages;
export type DevTranslate = (key: DevKey, params?: TranslateParams) => string;

export function useDevT(): DevTranslate {
  const locale = useLocale();
  return useMemo<DevTranslate>(
    () =>
      (key, params = {}) =>
        formatMessage(messages[key], params, locale),
    [locale],
  );
}
