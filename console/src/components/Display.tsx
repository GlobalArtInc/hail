import { useCallback, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../i18n';
import { Button } from './Button';
import { Icon } from './Icon';
import type { IconName } from './Icon';
import { errorMessageKey, isForbidden } from '../api/errorText';
import { isApiError } from '../api/errors';

export type Tone = 'neutral' | 'success' | 'warning' | 'danger' | 'accent' | 'dev';

export interface BadgeProps {
  tone?: Tone;
  icon?: IconName;
  children: ReactNode;
}

export function Badge({ tone = 'neutral', icon, children }: BadgeProps) {
  const className = tone === 'neutral' ? 'badge' : `badge badge-${tone}`;
  return (
    <span className={className}>
      {icon === undefined ? null : <Icon name={icon} size="sm" />}
      {children}
    </span>
  );
}

export type DotTone = 'neutral' | 'success' | 'warning' | 'danger';

export interface StatusDotProps {
  tone: DotTone;
  label: string;
}

export function StatusDot({ tone, label }: StatusDotProps) {
  const className = tone === 'neutral' ? 'dot' : `dot dot-${tone}`;
  return (
    <span className="dot-row">
      <span className={className} aria-hidden="true" />
      <span>{label}</span>
    </span>
  );
}

export interface ChipProps {
  icon?: IconName;
  children: ReactNode;
}

export function Chip({ icon, children }: ChipProps) {
  return (
    <span className="chip">
      {icon === undefined ? null : <Icon name={icon} size="sm" />}
      {children}
    </span>
  );
}

export interface AvatarProps {
  name: string;
  size?: 'md' | 'lg' | 'xl';
  src?: string | undefined;
}

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  const first = parts[0]?.charAt(0) ?? '';
  const last = parts.length > 1 ? (parts[parts.length - 1]?.charAt(0) ?? '') : '';
  return (first + last).toUpperCase();
}

export function Avatar({ name, size = 'md', src }: AvatarProps) {
  const [failed, setFailed] = useState<string | null>(null);
  return (
    <span
      className={size === 'md' ? 'avatar' : `avatar avatar-${size}`}
      aria-hidden="true"
      data-initials={initials(name)}
    >
      {src === undefined || failed === src ? null : (
        <img
          className="avatar-image"
          src={src}
          alt=""
          onError={() => {
            setFailed(src);
          }}
        />
      )}
    </span>
  );
}

export type BannerTone = 'info' | 'warning' | 'danger' | 'success';

const BANNER_ICON: Record<BannerTone, IconName> = {
  info: 'info',
  warning: 'alert',
  danger: 'circle-alert',
  success: 'check',
};

export interface BannerProps {
  tone: BannerTone;
  icon?: IconName | undefined;
  title?: string;
  role?: 'alert' | 'status';
  actions?: ReactNode;
  className?: string | undefined;
  children?: ReactNode;
}

export function Banner({ tone, icon, title, role, actions, className, children }: BannerProps) {
  return (
    <div
      className={['banner', `banner-${tone}`, className ?? ''].filter(Boolean).join(' ')}
      role={role}
    >
      <Icon name={icon ?? BANNER_ICON[tone]} />
      <div className="banner-body">
        {title === undefined ? null : <span className="banner-title">{title}</span>}
        {children}
      </div>
      {actions === undefined ? null : <div className="actions">{actions}</div>}
    </div>
  );
}

export function DevBanner() {
  return (
    <div className="dev-banner" role="status">
      <Icon name="alert" />
      <span>{t('console.dev.banner')}</span>
    </div>
  );
}

export interface EmptyStateProps {
  icon: IconName;
  title: string;
  body: string;
  actions?: ReactNode;
}

export function EmptyState({ icon, title, body, actions }: EmptyStateProps) {
  return (
    <div className="card">
      <div className="empty">
        <div className="empty-icon">
          <Icon name={icon} />
        </div>
        <h2>{title}</h2>
        <p>{body}</p>
        {actions === undefined ? null : <div className="actions">{actions}</div>}
      </div>
    </div>
  );
}

export interface ErrorStateProps {
  title: string;
  error: unknown;
  onRetry: () => void;
}

export interface ErrorSummary {
  code: string;
  request: string;
}

export function errorSummary(error: unknown): ErrorSummary {
  if (isApiError(error)) {
    return { code: error.code, request: error.requestId ?? '—' };
  }
  return { code: 'unexpected_error', request: '—' };
}

export function ErrorState({ title, error, onRetry }: ErrorStateProps) {
  const summary = errorSummary(error);
  return (
    <div className="card" role="alert">
      <div className="empty empty-error">
        <div className="empty-icon">
          <Icon name="circle-alert" />
        </div>
        <h2>{title}</h2>
        <p>{t(errorMessageKey(error))}</p>
        <p className="problem">
          {t('console.common.error.code', { code: summary.code, request: summary.request })}
        </p>
        {isForbidden(error) ? null : (
          <div className="actions">
            <Button variant="primary" icon="refresh" onClick={onRetry}>
              {t('console.common.retry')}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

export interface SkeletonProps {
  width?: number | string | undefined;
  large?: boolean | undefined;
  height?: number | undefined;
}

function cssLength(value: number | string | undefined): string {
  if (value === undefined) {
    return '';
  }
  return typeof value === 'number' ? `${String(value)}px` : value;
}

export function Skeleton({ width, large, height }: SkeletonProps) {
  const size = useCallback(
    (node: HTMLSpanElement | null) => {
      if (node !== null) {
        node.style.width = cssLength(width);
        node.style.height = cssLength(height);
      }
    },
    [width, height],
  );
  return (
    <span
      ref={size}
      className={large === true ? 'skeleton skeleton-lg' : 'skeleton'}
      aria-hidden="true"
    />
  );
}

const SKELETON_WIDTHS = [168, 194, 110, 136, 162, 188, 97, 175];

export interface TableSkeletonProps {
  label: string;
  columns: number;
  rows?: number;
}

export function TableSkeleton({ label, columns, rows = 6 }: TableSkeletonProps) {
  const columnIds = Array.from({ length: columns }, (_, index) => index);
  const rowIds = Array.from({ length: rows }, (_, index) => index);
  return (
    <div className="table-wrap" aria-busy="true">
      <p className="visually-hidden" role="status">
        {label}
      </p>
      <table className="table" aria-hidden="true">
        <thead>
          <tr>
            {columnIds.map((column) => (
              <th key={column}>
                <Skeleton width={60 + column * 17} />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rowIds.map((row) => (
            <tr key={row}>
              {columnIds.map((column) => (
                <td key={column}>
                  <Skeleton
                    width={SKELETON_WIDTHS[(row + column * 3) % SKELETON_WIDTHS.length]}
                    large={column === 0}
                  />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export interface CardSkeletonProps {
  label: string;
}

export function CardSkeleton({ label }: CardSkeletonProps) {
  return (
    <div className="card" aria-busy="true">
      <div className="card-body stack">
        <p className="visually-hidden" role="status">
          {label}
        </p>
        <Skeleton width="40%" large />
        <Skeleton width="80%" />
        <Skeleton width="65%" />
        <Skeleton width="72%" />
      </div>
    </div>
  );
}

export interface PageHeadProps {
  title: string;
  description?: string;
  actions?: ReactNode;
}

export function PageHead({ title, description, actions }: PageHeadProps) {
  return (
    <div className="page-head">
      <div>
        <h1>{title}</h1>
        {description === undefined ? null : <p>{description}</p>}
      </div>
      {actions === undefined ? null : <div className="actions">{actions}</div>}
    </div>
  );
}
