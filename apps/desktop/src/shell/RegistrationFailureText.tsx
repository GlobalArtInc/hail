import type { RegistrationFailure } from '../backend/types';
import { useT } from '../i18n/react';
import { failureBodyKey } from './status';

interface RegistrationFailureTextProps {
  readonly failure: RegistrationFailure | null;
}

export function RegistrationFailureText({ failure }: RegistrationFailureTextProps) {
  const t = useT();
  const reply = failure?.text ?? null;
  return (
    <>
      {t(failureBodyKey(failure))}
      {reply === null ? null : (
        <>
          <br />
          <span className="mono">{t('app.reg_failed.reply', { reply })}</span>
        </>
      )}
    </>
  );
}
