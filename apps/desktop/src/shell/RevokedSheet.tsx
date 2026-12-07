import { useActions } from '../backend/react';
import { Button, Sheet } from '../design';
import { useT } from '../i18n/react';

export function RevokedSheet() {
  const t = useT();
  const actions = useActions();
  return (
    <Sheet
      role="alertdialog"
      title={t('app.revoked.title')}
      description={t('app.revoked.body')}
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
