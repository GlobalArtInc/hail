import { useActions } from '../backend/react';
import { Button, Sheet } from '../design';
import { useT } from '../i18n/react';
import { useNavigate } from '../router/route';

export function RevokedSheet() {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  return (
    <Sheet
      role="alertdialog"
      title={t('app.revoked.title')}
      description={t('app.revoked.body')}
      footer={
        <>
          <Button
            data-autofocus
            onClick={() => {
              actions.dismissRevoked();
            }}
          >
            {t('app.revoked.later')}
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              actions.dismissRevoked();
              navigate('signin');
            }}
          >
            {t('app.revoked.sign_in')}
          </Button>
        </>
      }
    />
  );
}
