import { useActions, useSnapshot } from '../../backend/react';
import { partyLabel, partyTitle } from '../../backend/party';
import { Avatar, Icon } from '../../design';
import { useLocale, useT } from '../../i18n/react';
import { useCompact } from '../../shell/useCompact';
import { isHeld, lineStatus } from './callText';

export function LineCards() {
  const t = useT();
  const locale = useLocale();
  const snapshot = useSnapshot();
  const actions = useActions();
  const compact = useCompact();
  const focusedId = snapshot.focusedCallId ?? snapshot.calls[0]?.id;
  return (
    <ul className={`lines${compact ? ' lines-stacked' : ''}`} aria-label={t('app.call.lines')}>
      {snapshot.calls.map((call) => {
        const account = snapshot.accounts.find((entry) => entry.id === call.accountId);
        return (
          <li key={call.id} className="line-item">
            <button
              type="button"
              className="line-card"
              aria-current={call.id === focusedId ? 'true' : undefined}
              onClick={() => {
                actions.focusCall(call.id);
              }}
            >
              <Avatar name={call.party.name} />
              <div title={partyTitle(call.party)}>
                <strong>{partyLabel(call.party)}</strong>
                <span className={isHeld(call) ? 'state-hold' : undefined}>
                  {lineStatus(call, t, locale)}
                </span>
                <span>
                  {t('app.call.card_meta', {
                    line: call.line + 1,
                    account: account?.label ?? '',
                  })}
                </span>
              </div>
              {isHeld(call) ? <Icon name="pause" /> : null}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
