import { useActions } from '../../backend/react';
import { Button } from '../../design';
import { useT } from '../../i18n/react';
import { useNavigate } from '../../router/route';

export function WithoutServer() {
  const t = useT();
  const actions = useActions();
  const navigate = useNavigate();
  return (
    <div className="stack stack-tight hint-center">
      <Button
        variant="ghost"
        wide
        onClick={() => {
          actions.continueWithoutServer();
          navigate('keypad');
        }}
      >
        {t('app.signin.no_server')}
      </Button>
      <p className="hint">{t('app.signin.no_server.hint')}</p>
    </div>
  );
}

export function DifferentServer() {
  const t = useT();
  const actions = useActions();
  return (
    <Button
      variant="ghost"
      wide
      icon="arrow-left"
      onClick={() => {
        actions.signInRestart();
      }}
    >
      {t('app.signin.other_server')}
    </Button>
  );
}
