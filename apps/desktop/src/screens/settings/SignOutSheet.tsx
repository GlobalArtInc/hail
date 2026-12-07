import { useActions } from '../../backend/react';
import { Button, Sheet } from '../../design';
import { useT } from '../../i18n/react';

interface SignOutSheetProps {
  readonly organisation: string | null;
  readonly onClose: () => void;
}

export function SignOutSheet({ organisation, onClose }: SignOutSheetProps) {
  const t = useT();
  const actions = useActions();
  return (
    <Sheet
      role="alertdialog"
      title={
        organisation === null
          ? t('app.settings.accounts.sign_out.title_unnamed')
          : t('app.settings.accounts.sign_out.title', { org: organisation })
      }
      description={t('app.settings.accounts.sign_out.body')}
      onClose={onClose}
      footer={
        <>
          <Button data-autofocus onClick={onClose}>
            {t('app.cancel')}
          </Button>
          <Button
            variant="danger"
            onClick={() => {
              actions.signOut();
              onClose();
            }}
          >
            {t('app.settings.accounts.sign_out.confirm')}
          </Button>
        </>
      }
    />
  );
}
