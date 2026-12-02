import { useId } from 'react';
import type { ReactNode } from 'react';
import { t } from '../i18n';
import { Icon } from './Icon';

export interface FieldIds {
  id: string;
  describedBy: string;
  invalid: boolean;
}

export interface FieldProps {
  label: string;
  id?: string | undefined;
  optional?: boolean | undefined;
  hint?: string | undefined;
  error?: string | undefined;
  hideLabel?: boolean | undefined;
  children: (ids: FieldIds) => ReactNode;
}

export function Field({ label, id, optional, hint, error, hideLabel, children }: FieldProps) {
  const generated = useId();
  const fieldId = id ?? generated;
  const hintId = `${fieldId}-hint`;
  const errorId = `${fieldId}-error`;
  const describedBy = [hint === undefined ? null : hintId, errorId].filter(Boolean).join(' ');
  return (
    <div className="field">
      <label className={hideLabel === true ? 'label visually-hidden' : 'label'} htmlFor={fieldId}>
        {label}
        {optional === true ? (
          <>
            {' '}
            <span className="optional">{t('console.common.optional')}</span>
          </>
        ) : null}
      </label>
      {children({ id: fieldId, describedBy, invalid: error !== undefined })}
      {hint === undefined ? null : (
        <p className="hint" id={hintId}>
          {hint}
        </p>
      )}
      <div id={errorId} aria-live="polite">
        {error === undefined ? null : (
          <p className="error-text">
            <Icon name="circle-alert" size="sm" />
            <span>{error}</span>
          </p>
        )}
      </div>
    </div>
  );
}
