import { useActions, useSnapshot } from '../backend/react';
import { Button, Sheet } from '../design';
import { useT } from '../i18n/react';

export function RevokedSheet() {
  const t = useT();
  const actions = useActions();
  const user = useSnapshot().user;
  return (
    <Sheet
      role="alertdialog"
      title={t('app.revoked.title')}
      description={
        user === null
          ? t('app.revoked.body_plain')
          : t('app.revoked.body', { org: user.organisation })
      }
      footer={
        <Button
          variant="primary"
          data-autofocus
          onClick={() => {
            actions.dismissRevoked();
          }}
        >
          {t('app.revoked.ok')}
        </Button>
      }
    />
  );
}
