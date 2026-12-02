import { t } from '../i18n';
import { Button } from './Button';
import { Icon } from './Icon';

export interface PaginationProps {
  summary: string;
  hasPrevious: boolean;
  hasNext: boolean;
  onPrevious: () => void;
  onNext: () => void;
  previousLabel?: string;
  nextLabel?: string;
}

export function Pagination({
  summary,
  hasPrevious,
  hasNext,
  onPrevious,
  onNext,
  previousLabel = t('console.common.prev'),
  nextLabel = t('console.common.next'),
}: PaginationProps) {
  return (
    <nav className="pagination" aria-label={t('console.common.pagination')}>
      <span role="status">{summary}</span>
      <div className="pager">
        <Button size="sm" disabled={!hasPrevious} onClick={onPrevious}>
          <Icon name="chevron-left" size="sm" />
          {previousLabel}
        </Button>
        <Button size="sm" disabled={!hasNext} onClick={onNext}>
          {nextLabel}
          <Icon name="chevron-right" size="sm" />
        </Button>
      </div>
    </nav>
  );
}
