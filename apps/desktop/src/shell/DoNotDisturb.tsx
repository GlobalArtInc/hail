import { useActions, useSnapshot } from '../backend/react';
import { Chip, IconButton } from '../design';
import { useT } from '../i18n/react';
import { useActionGuard } from '../screens/useActionGuard';

export function DoNotDisturb() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const enabled = snapshot.settings.doNotDisturb;
  const guard = useActionGuard(String(enabled));
  return (
    <>
      {enabled ? <Chip icon="bell-off">{t('app.dnd.on')}</Chip> : null}
      <IconButton
        icon="bell-off"
        label={t('app.dnd')}
        aria-pressed={enabled}
        disabled={guard.busy}
        onClick={() => {
          guard.run(() => {
            actions.setDoNotDisturb(!enabled);
          });
        }}
      />
    </>
  );
}
