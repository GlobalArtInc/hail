import type { ComponentPropsWithRef } from 'react';
import { TextField } from './TextField';

export interface SecretFieldProps extends Omit<
  ComponentPropsWithRef<'input'>,
  'type' | 'value' | 'onChange' | 'defaultValue' | 'spellCheck'
> {
  label: string;
  onValueChange?: ((value: string) => void) | undefined;
  hint?: string | undefined;
  error?: string | undefined;
  optional?: boolean | undefined;
  hideLabel?: boolean | undefined;
}

export function SecretField({
  label,
  onValueChange,
  hint,
  error,
  optional,
  hideLabel,
  autoComplete = 'new-password',
  ...rest
}: SecretFieldProps) {
  return (
    <TextField
      {...rest}
      label={label}
      type="password"
      onChange={
        onValueChange === undefined
          ? undefined
          : (event) => {
              onValueChange(event.target.value);
            }
      }
      hint={hint}
      error={error}
      optional={optional}
      hideLabel={hideLabel}
      autoComplete={autoComplete}
      spellCheck={false}
      autoCapitalize="off"
      autoCorrect="off"
    />
  );
}

export function readSecret(input: HTMLInputElement | null): string {
  return input === null ? '' : input.value;
}
