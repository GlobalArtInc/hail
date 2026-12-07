import { Chip } from '../../design';
import { useT } from '../../i18n/react';

interface DomainChipProps {
  readonly domain: string | null;
}

export function DomainChip({ domain }: DomainChipProps) {
  const t = useT();
  if (domain === null || domain === '') {
    return null;
  }
  return (
    <span className="domain-chip" role="group" aria-label={t('app.signin.server_chip')}>
      <Chip icon="lock">
        <span className="mono">{domain}</span>
      </Chip>
    </span>
  );
}
