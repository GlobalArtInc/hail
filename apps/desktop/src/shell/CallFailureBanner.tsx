import { displayNumber } from '../backend/party';
import { Banner, IconButton } from '../design';
import { useT } from '../i18n/react';
import { useCallFailureNotice } from './callFailure';
import { failureReasonKey } from './callFailureText';

export function CallFailureBanner() {
  const t = useT();
  const { failure, dismiss } = useCallFailureNotice();
  if (failure === null) {
    return null;
  }
  const label = t('app.callfail.dismiss');
  return (
    <div className="pane-banner">
      <Banner
        tone="danger"
        icon="circle-alert"
        role="alert"
        title={t('app.callfail.title')}
        actions={
          <IconButton size="sm" icon="x" label={label} aria-label={label} onClick={dismiss} />
        }
      >
        {t('app.callfail.body', {
          number: displayNumber(failure.number),
          reason: t(failureReasonKey(failure), { status: failure.status ?? 0 }),
        })}
      </Banner>
    </div>
  );
}
