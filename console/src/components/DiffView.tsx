import { t } from '../i18n';
import type { AuditDiffRow, JsonValue } from '../api/contract';

export function formatDiffValue(value: JsonValue): string {
  return typeof value === 'string' ? value : JSON.stringify(value);
}

export interface DiffViewProps {
  rows: readonly AuditDiffRow[];
}

export function DiffView({ rows }: DiffViewProps) {
  if (rows.length === 0) {
    return <p className="hint">{t('console.audit.no_changes')}</p>;
  }
  return (
    <div className="diff" role="table" aria-label={t('console.audit.diff')}>
      <div role="row" className="diff-row diff-head">
        <div className="h" role="columnheader">
          {t('console.audit.diff.field')}
        </div>
        <div className="h" role="columnheader">
          {t('console.audit.diff.before')}
        </div>
        <div className="h" role="columnheader">
          {t('console.audit.diff.after')}
        </div>
      </div>
      {rows.map((row) => (
        <div role="row" className="diff-row" key={row.field}>
          <div className="key" role="rowheader">
            {row.field}
          </div>
          <div className="before" role="cell">
            {formatDiffValue(row.before)}
          </div>
          <div className="after" role="cell">
            {formatDiffValue(row.after)}
          </div>
        </div>
      ))}
    </div>
  );
}
