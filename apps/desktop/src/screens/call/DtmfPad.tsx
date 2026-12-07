import { useEffect } from 'react';
import { useKeyTone } from '../../audio/react';
import { useActions } from '../../backend/react';
import type { Call } from '../../backend/types';
import { Button, KeypadKey } from '../../design';
import { useT } from '../../i18n/react';
import { KEYPAD_KEYS } from '../keypadKeys';
import { HangUpControl } from './CallControls';

interface DtmfPadProps {
  readonly call: Call;
  readonly suspended: boolean;
  readonly onHide: () => void;
}

const DTMF_PATTERN = /^[0-9*#]$/;

export function dtmfAllowed(call: Call): boolean {
  return call.phase === 'talking' && !call.ending && !call.holdPending;
}

export function DtmfPad({ call, suspended, onHide }: DtmfPadProps) {
  const t = useT();
  const actions = useActions();
  const playKeyTone = useKeyTone();
  const allowed = dtmfAllowed(call);
  const callId = call.id;

  useEffect(() => {
    if (suspended || !allowed) {
      return undefined;
    }
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      const typing = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
      const modified = event.metaKey || event.ctrlKey || event.altKey;
      if (!event.repeat && !typing && !modified && DTMF_PATTERN.test(event.key)) {
        playKeyTone(event.key);
        actions.sendDtmf(callId, event.key);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
    };
  }, [suspended, allowed, callId, actions, playKeyTone]);

  return (
    <div className="dtmf">
      <p className="dtmf-sent" aria-live="polite">
        {call.dtmfSent.split('').join(' ')}
      </p>
      <div className="keypad" role="group" aria-label={t('app.call.keypad')}>
        {KEYPAD_KEYS.map((key) => (
          <KeypadKey
            key={key.digit}
            digit={key.digit}
            letters={key.letters}
            disabled={!allowed}
            onPress={(digit) => {
              playKeyTone(digit);
              actions.sendDtmf(callId, digit);
            }}
          />
        ))}
      </div>
      <div className="row">
        <Button onClick={onHide}>{t('app.call.hide_keypad')}</Button>
      </div>
      <div className="end-row">
        <HangUpControl call={call} />
      </div>
    </div>
  );
}
