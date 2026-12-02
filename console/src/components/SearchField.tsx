import type { ComponentPropsWithoutRef } from 'react';
import { Icon } from './Icon';

export interface SearchFieldProps extends Omit<
  ComponentPropsWithoutRef<'input'>,
  'type' | 'value' | 'onChange' | 'aria-label'
> {
  label: string;
  value: string;
  onValueChange: (value: string) => void;
}

export function SearchField({ label, value, onValueChange, ...rest }: SearchFieldProps) {
  return (
    <div className="input-search">
      <Icon name="search" />
      <input
        {...rest}
        className="input"
        type="search"
        aria-label={label}
        placeholder={label}
        value={value}
        onChange={(event) => {
          onValueChange(event.target.value);
        }}
      />
    </div>
  );
}
