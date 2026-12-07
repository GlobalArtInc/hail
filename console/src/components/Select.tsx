import type { ComponentPropsWithRef } from 'react';
import { Field } from './Field';

export interface SelectOption {
  value: string;
  label: string;
  lang?: string | undefined;
}

export interface SelectProps extends Omit<ComponentPropsWithRef<'select'>, 'children'> {
  label: string;
  options: readonly SelectOption[];
  hint?: string | undefined;
  error?: string | undefined;
  optional?: boolean | undefined;
  hideLabel?: boolean | undefined;
}

export function Select({
  label,
  options,
  hint,
  error,
  optional,
  hideLabel,
  id,
  className,
  ...rest
}: SelectProps) {
  return (
    <Field
      label={label}
      id={id}
      hint={hint}
      error={error}
      optional={optional}
      hideLabel={hideLabel}
    >
      {(ids) => (
        <select
          {...rest}
          id={ids.id}
          className={['select', className ?? ''].filter(Boolean).join(' ')}
          aria-describedby={ids.describedBy}
          aria-invalid={ids.invalid ? 'true' : undefined}
        >
          {options.map((option) => (
            <option key={option.value} value={option.value} lang={option.lang}>
              {option.label}
            </option>
          ))}
        </select>
      )}
    </Field>
  );
}
