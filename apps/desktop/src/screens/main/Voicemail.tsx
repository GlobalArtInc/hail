import { EmptyState } from '../../design';
import { useT } from '../../i18n/react';
import { MainFrame } from '../../shell/MainFrame';

export function Voicemail() {
  const t = useT();
  return (
    <MainFrame route="voicemail" title={t('app.nav.voicemail')}>
      <EmptyState
        icon="voicemail"
        title={t('app.voicemail.empty.title')}
        body={t('app.voicemail.empty.body')}
      />
    </MainFrame>
  );
}
