import { useId } from 'react';
import type { ComponentPropsWithoutRef, ReactNode } from 'react';

export interface SwitchProps extends Omit<
  ComponentPropsWithoutRef<'input'>,
  'type' | 'role' | 'onChange'
> {
  label: ReactNode;
  hint?: string | undefined;
  hideLabel?: boolean | undefined;
  plainLabel?: boolean | undefined;
  onCheckedChange: (checked: boolean) => void;
}

export function Switch({
  label,
  hint,
  hideLabel,
  plainLabel,
  onCheckedChange,
  id,
  ...rest
}: SwitchProps) {
  const generated = useId();
  const switchId = id ?? generated;
  const hintId = `${switchId}-hint`;
  return (
    <div className="switch-row">
      <div>
        <label
          className={
            hideLabel === true ? 'visually-hidden' : plainLabel === true ? undefined : 'label'
          }
          htmlFor={switchId}
        >
          {label}
        </label>
        {hint === undefined ? null : (
          <p className="hint" id={hintId}>
            {hint}
          </p>
        )}
      </div>
      <input
        {...rest}
        id={switchId}
        className="switch"
        type="checkbox"
        role="switch"
        aria-describedby={hint === undefined ? rest['aria-describedby'] : hintId}
        onChange={(event) => {
          onCheckedChange(event.target.checked);
        }}
      />
    </div>
  );
}

export interface CheckboxProps extends Omit<
  ComponentPropsWithoutRef<'input'>,
  'type' | 'onChange'
> {
  label: ReactNode;
  onCheckedChange: (checked: boolean) => void;
}

export function Checkbox({ label, onCheckedChange, ...rest }: CheckboxProps) {
  return (
    <label className="check">
      <input
        {...rest}
        type="checkbox"
        onChange={(event) => {
          onCheckedChange(event.target.checked);
        }}
      />
      <span>{label}</span>
    </label>
  );
}

export interface RadioProps extends Omit<ComponentPropsWithoutRef<'input'>, 'type' | 'onChange'> {
  label: ReactNode;
  onSelect: () => void;
}

export function Radio({ label, onSelect, ...rest }: RadioProps) {
  return (
    <label className="check">
      <input
        {...rest}
        type="radio"
        onChange={() => {
          onSelect();
        }}
      />
      <span>{label}</span>
    </label>
  );
}

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string> {
  name: string;
  label: string;
  options: readonly SegmentedOption<T>[];
  value: T;
  onValueChange: (value: T) => void;
}

export function SegmentedControl<T extends string>({
  name,
  label,
  options,
  value,
  onValueChange,
}: SegmentedControlProps<T>) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={option.value}>
          <input
            type="radio"
            name={name}
            value={option.value}
            checked={option.value === value}
            disabled={option.disabled === true}
            onChange={() => {
              onValueChange(option.value);
            }}
          />
          {option.label}
        </label>
      ))}
    </div>
  );
}

export interface LayerTabsProps<T extends string> {
  label: string;
  options: readonly SegmentedOption<T>[];
  value: T;
  onValueChange: (value: T) => void;
}

export function LayerTabs<T extends string>({
  label,
  options,
  value,
  onValueChange,
}: LayerTabsProps<T>) {
  return (
    <SegmentedControl
      name="policy-layer"
      label={label}
      options={options}
      value={value}
      onValueChange={onValueChange}
    />
  );
}
