import type { CredentialMode } from '../api/contract';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import { AVAILABLE_CREDENTIAL_MODES, CREDENTIAL_MODES } from '../validation/rules';
import { Radio } from './Controls';

const LABELS: Record<CredentialMode, MessageKey> = {
  static: 'console.sip.credentials.static',
  edge: 'console.sip.credentials.edge',
  ephemeral: 'console.sip.credentials.ephemeral',
};

const HINTS: Record<CredentialMode, MessageKey> = {
  static: 'console.sip.credentials.static.hint',
  edge: 'console.sip.credentials.edge.hint',
  ephemeral: 'console.sip.credentials.ephemeral.hint',
};

export interface CredentialModeChoiceProps {
  name: string;
  legend: string;
  hint?: string | undefined;
  value: CredentialMode;
  onValueChange: (mode: CredentialMode) => void;
}

export function CredentialModeChoice({
  name,
  legend,
  hint,
  value,
  onValueChange,
}: CredentialModeChoiceProps) {
  return (
    <fieldset className="field-block no-border">
      <legend className="label">{legend}</legend>
      {CREDENTIAL_MODES.map((mode) => (
        <Radio
          key={mode}
          name={name}
          checked={value === mode}
          disabled={!AVAILABLE_CREDENTIAL_MODES.includes(mode)}
          onSelect={() => {
            onValueChange(mode);
          }}
          label={
            <>
              <strong>{t(LABELS[mode])}</strong>
              <br />
              <span className="hint">{t(HINTS[mode])}</span>
            </>
          }
        />
      ))}
      {hint === undefined ? null : <p className="hint">{hint}</p>}
    </fieldset>
  );
}
