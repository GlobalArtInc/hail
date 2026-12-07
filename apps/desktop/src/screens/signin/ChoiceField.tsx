import { useId } from 'react';
import type { ChallengeField } from '../../backend/types';
import { Select } from '../../design';
import { useT } from '../../i18n/react';

const RADIO_LIMIT = 4;

interface ChoiceFieldProps {
  readonly field: ChallengeField;
  readonly value: string;
  readonly onChange: (value: string) => void;
}

export function ChoiceField({ field, value, onChange }: ChoiceFieldProps) {
  const t = useT();
  const id = useId();
  const options = field.options ?? [];
  const optional = field.required ? undefined : (
    <span className="optional"> {t('app.optional')}</span>
  );
  if (options.length <= RADIO_LIMIT) {
    return (
      <div
        className="choice"
        role="radiogroup"
        aria-required={field.required}
        aria-labelledby={`${id}-label`}
      >
        <span className="label" id={`${id}-label`}>
          {field.label}
          {optional}
        </span>
        {options.map((option) => (
          <label key={option.value} className="check">
            <input
              type="radio"
              name={`${id}-${field.name}`}
              value={option.value}
              checked={value === option.value}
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
  return (
    <div className="field">
      <label className="label" htmlFor={id}>
        {field.label}
        {optional}
      </label>
      <Select
        id={id}
        value={value}
        required={field.required}
        options={[{ value: '', label: t('app.signin.choose') }, ...options]}
        onChange={onChange}
      />
    </div>
  );
}
