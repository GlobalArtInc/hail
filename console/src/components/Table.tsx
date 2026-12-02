import type { ReactNode } from 'react';
import { Icon } from './Icon';

export type SortDirection = 'ascending' | 'descending';

export interface Column<T> {
  id: string;
  header: string;
  cell: (row: T) => ReactNode;
  primary?: boolean;
  numeric?: boolean;
  actions?: boolean;
  sorted?: SortDirection;
}

export interface DataTableProps<T> {
  label: string;
  rows: readonly T[];
  rowKey: (row: T) => string;
  columns: readonly Column<T>[];
  rowClassName?: (row: T) => string | undefined;
  selectedKey?: string | null;
  busy?: boolean;
}

export function DataTable<T>({
  label,
  rows,
  rowKey,
  columns,
  rowClassName,
  selectedKey,
  busy,
}: DataTableProps<T>) {
  return (
    <div className="table-wrap" aria-busy={busy === true ? 'true' : undefined}>
      <table className="table table-cards">
        <caption className="visually-hidden">{label}</caption>
        <thead>
          <tr>
            {columns.map((column) => (
              <th key={column.id} scope="col" aria-sort={column.sorted}>
                {column.actions === true ? (
                  <span className="visually-hidden">{column.header}</span>
                ) : (
                  <span className="sort-label">
                    {column.header}
                    {column.sorted === undefined ? null : (
                      <Icon
                        name={column.sorted === 'ascending' ? 'sort-asc' : 'sort-desc'}
                        size="sm"
                      />
                    )}
                  </span>
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const key = rowKey(row);
            const classes = [
              rowClassName?.(row) ?? '',
              selectedKey === key ? 'row-selected' : '',
            ].filter(Boolean);
            return (
              <tr key={key} className={classes.length > 0 ? classes.join(' ') : undefined}>
                {columns.map((column) => {
                  const classNames = [
                    column.primary === true ? 'cell-primary' : '',
                    column.numeric === true ? 'num' : '',
                    column.actions === true ? 'actions-col' : '',
                  ].filter(Boolean);
                  return (
                    <td
                      key={column.id}
                      className={classNames.length > 0 ? classNames.join(' ') : undefined}
                      data-label={
                        column.primary === true || column.actions === true
                          ? undefined
                          : column.header
                      }
                    >
                      {column.cell(row)}
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
