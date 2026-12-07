import { useId, useState } from 'react';
import type { ChangeEvent, ComponentPropsWithRef, ReactNode } from 'react';
import { useT } from '../i18n/react';
import { Icon } from './Icon';

export interface SelectOption {
  readonly value: string;
  readonly label: string;
}

interface FieldChromeProps {
  readonly label: string;
  readonly optionalLabel?: string | undefined;
  readonly hint?: string | undefined;
  readonly error?: ReactNode;
  readonly row?: boolean | undefined;
}

interface TextFieldProps
  extends
    FieldChromeProps,
    Omit<ComponentPropsWithRef<'input'>, 'className' | 'id' | 'aria-invalid' | 'aria-describedby'> {
  readonly mono?: boolean | undefined;
  readonly large?: boolean | undefined;
}

interface SecretFieldProps
  extends
    FieldChromeProps,
    Omit<
      ComponentPropsWithRef<'input'>,
      'className' | 'id' | 'type' | 'aria-invalid' | 'aria-describedby'
    > {
  readonly invalid?: boolean | undefined;
}

interface SegmentedProps {
  readonly label: string;
  readonly name: string;
  readonly value: string;
  readonly options: readonly SelectOption[];
  readonly onChange: (value: string) => void;
}

interface SelectProps {
  readonly id: string;
  readonly leading?: ReactNode;
  readonly value: string;
  readonly options: readonly SelectOption[];
  readonly onChange: (value: string) => void;
  readonly disabled?: boolean | undefined;
  readonly required?: boolean | undefined;
}

interface CheckboxProps {
  readonly checked: boolean;
  readonly onChange: (checked: boolean) => void;
  readonly children: ReactNode;
  readonly disabled?: boolean | undefined;
}

interface SwitchProps {
  readonly label: string;
  readonly checked: boolean;
  readonly onChange: (checked: boolean) => void;
  readonly disabled?: boolean | undefined;
}

interface SearchFieldProps extends Omit<
  ComponentPropsWithRef<'input'>,
  'className' | 'type' | 'aria-label'
> {
  readonly label: string;
  readonly compact?: boolean | undefined;
}

interface FieldChromeInnerProps extends FieldChromeProps {
  readonly inputId: string;
  readonly hintId: string;
  readonly errorId: string;
  readonly children: ReactNode;
}

function describedBy(hintId: string | null, errorId: string | null): string | undefined {
  const ids = [hintId, errorId].filter((id): id is string => id !== null);
  return ids.length === 0 ? undefined : ids.join(' ');
}

function FieldChrome({
  inputId,
  label,
  optionalLabel,
  hint,
  error,
  hintId,
  errorId,
  row,
  children,
}: FieldChromeInnerProps) {
  const labelNode = (
    <label className="label" htmlFor={inputId}>
      {label}
      {optionalLabel === undefined ? null : <span className="optional"> {optionalLabel}</span>}
    </label>
  );
  const body = (
    <>
      {children}
      {hint === undefined ? null : (
        <span className="hint" id={hintId}>
          {hint}
        </span>
      )}
      {error === undefined ? null : (
        <p className="error-text" id={errorId} role="alert">
          <Icon name="circle-alert" size="sm" />
          <span>{error}</span>
        </p>
      )}
    </>
  );
  if (row === true) {
    return (
      <>
        {labelNode}
        <div className="stack stack-tight">{body}</div>
      </>
    );
  }
  return (
    <div className="field">
      {labelNode}
      {body}
    </div>
  );
}

export function TextField({
  label,
  optionalLabel,
  hint,
  error,
  row,
  mono = false,
  large = false,
  ...rest
}: TextFieldProps) {
  const id = useId();
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  const className = `input${mono ? ' input-mono' : ''}${large ? ' input-code' : ''}`;
  return (
    <FieldChrome
      inputId={id}
      label={label}
      optionalLabel={optionalLabel}
      hint={hint}
      error={error}
      row={row}
      hintId={hintId}
      errorId={errorId}
    >
      <input
        {...rest}
        id={id}
        className={className}
        aria-invalid={error === undefined ? undefined : true}
        aria-describedby={describedBy(
          hint === undefined ? null : hintId,
          error === undefined ? null : errorId,
        )}
      />
    </FieldChrome>
  );
}

export function SecretField({
  label,
  optionalLabel,
  hint,
  error,
  row,
  invalid = false,
  ...rest
}: SecretFieldProps) {
  const t = useT();
  const id = useId();
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  const [shown, setShown] = useState(false);
  const flagged = invalid || error !== undefined;
  return (
    <FieldChrome
      inputId={id}
      label={label}
      optionalLabel={optionalLabel}
      hint={hint}
      error={error}
      row={row}
      hintId={hintId}
      errorId={errorId}
    >
      <div className="input-group">
        <input
          {...rest}
          id={id}
          className="input"
          type={shown ? 'text' : 'password'}
          aria-invalid={flagged ? true : undefined}
          aria-describedby={describedBy(
            hint === undefined ? null : hintId,
            error === undefined ? null : errorId,
          )}
        />
        <button
          type="button"
          className="btn"
          aria-pressed={shown}
          onClick={() => {
            setShown((current) => !current);
          }}
        >
          {t('app.signin.show')}
        </button>
      </div>
    </FieldChrome>
  );
}

export function SearchField({ label, compact = false, ...rest }: SearchFieldProps) {
  return (
    <div className={`input-search${compact ? ' input-search-compact' : ''}`}>
      <Icon name="search" />
      <input {...rest} className="input" type="search" aria-label={label} placeholder={label} />
    </div>
  );
}

export function Select({ id, leading, value, options, onChange, disabled, required }: SelectProps) {
  return (
    <span className="popup popup-select">
      {leading}
      <select
        id={id}
        value={value}
        disabled={disabled}
        aria-required={required}
        onChange={(event: ChangeEvent<HTMLSelectElement>) => {
          onChange(event.target.value);
        }}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      <Icon name="chevron-updown" size="sm" />
    </span>
  );
}

export function Checkbox({ checked, onChange, children, disabled }: CheckboxProps) {
  return (
    <label className="check">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
      />
      <span>{children}</span>
    </label>
  );
}

export function Switch({ label, checked, onChange, disabled }: SwitchProps) {
  return (
    <input
      className="switch"
      type="checkbox"
      role="switch"
      aria-label={label}
      checked={checked}
      disabled={disabled}
      onChange={(event) => {
        onChange(event.target.checked);
      }}
    />
  );
}

export function Segmented({ label, name, value, options, onChange }: SegmentedProps) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={option.value}>
          <input
            type="radio"
            name={name}
            value={option.value}
            checked={option.value === value}
            onChange={() => {
              onChange(option.value);
            }}
          />
          <span>{option.label}</span>
        </label>
      ))}
    </div>
  );
}
