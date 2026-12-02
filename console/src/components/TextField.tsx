import type { ComponentPropsWithRef } from 'react';
import { Field } from './Field';

export interface TextFieldProps extends ComponentPropsWithRef<'input'> {
  label: string;
  hint?: string | undefined;
  error?: string | undefined;
  optional?: boolean | undefined;
  mono?: boolean | undefined;
  hideLabel?: boolean | undefined;
}

export function TextField({
  label,
  hint,
  error,
  optional,
  mono,
  hideLabel,
  id,
  className,
  ...rest
}: TextFieldProps) {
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
        <input
          {...rest}
          id={ids.id}
          className={['input', mono === true ? 'input-mono' : '', className ?? '']
            .filter(Boolean)
            .join(' ')}
          aria-describedby={ids.describedBy}
          aria-invalid={ids.invalid ? 'true' : undefined}
        />
      )}
    </Field>
  );
}
