import { useState } from 'react';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { Select } from '../components/Select';
import type { SelectOption } from '../components/Select';
import { LOCALES, LOCALE_NAMES, getLocale, t } from '../i18n';
import { isLocale } from '../i18n/locale';
import { useLocale } from './LocaleProvider';

const OPTIONS: readonly SelectOption[] = LOCALES.map((locale) => ({
  value: locale,
  label: LOCALE_NAMES[locale],
  lang: locale,
}));

export interface LanguageDialogProps {
  onClose: () => void;
}

export function LanguageDialog({ onClose }: LanguageDialogProps) {
  const { choose } = useLocale();
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      title={t('console.user_menu.language')}
      onClose={onClose}
      footer={<Button onClick={onClose}>{t('console.common.close')}</Button>}
    >
      <Select
        label={t('console.user_menu.language')}
        hideLabel
        options={OPTIONS}
        value={getLocale()}
        disabled={pending}
        data-autofocus
        onChange={(event) => {
          const next = event.target.value;
          if (!isLocale(next)) {
            return;
          }
          setPending(true);
          void choose(next).finally(() => {
            setPending(false);
          });
        }}
      />
    </Dialog>
  );
}
