import type { ReactNode } from 'react';
import { useT } from '../i18n/react';
import { Icon } from './Icon';
import type { IconName } from './Icon';

export type BannerTone = 'neutral' | 'info' | 'warning' | 'danger' | 'success';
export type BannerRole = 'status' | 'alert';
export type DotTone = 'success' | 'warning' | 'danger' | 'ring' | 'neutral';
export type BadgeTone = 'neutral' | 'success' | 'warning' | 'danger' | 'accent' | 'dev';
export type SkeletonWidth = 'w25' | 'w30' | 'w40' | 'w55';

interface BannerProps {
  readonly tone?: BannerTone | undefined;
  readonly icon?: IconName | undefined;
  readonly title?: string | undefined;
  readonly role?: BannerRole | undefined;
  readonly children?: ReactNode;
  readonly actions?: ReactNode;
}

interface LiveRegionProps {
  readonly children?: ReactNode;
}

interface SpinnerProps {
  readonly large?: boolean | undefined;
  readonly inline?: boolean | undefined;
}

interface StatusDotProps {
  readonly tone: DotTone;
}

interface BadgeProps {
  readonly tone?: BadgeTone | undefined;
  readonly icon?: IconName | undefined;
  readonly children: ReactNode;
}

interface CounterProps {
  readonly count: number;
  readonly label: string;
  readonly neutral?: boolean | undefined;
}

interface ChipProps {
  readonly icon?: IconName | undefined;
  readonly tone?: 'warning' | undefined;
  readonly children: ReactNode;
}

interface EmptyStateProps {
  readonly icon: IconName;
  readonly title: string;
  readonly body: string;
  readonly error?: boolean | undefined;
  readonly actions?: ReactNode;
}

interface SkeletonRowProps {
  readonly primary: SkeletonWidth;
  readonly secondary: SkeletonWidth;
}

interface SkeletonListProps {
  readonly label: string;
}

const BANNER_CLASS: Readonly<Record<BannerTone, string>> = {
  neutral: 'banner',
  info: 'banner banner-info',
  warning: 'banner banner-warning',
  danger: 'banner banner-danger',
  success: 'banner banner-success',
};

const DOT_CLASS: Readonly<Record<DotTone, string>> = {
  success: 'dot dot-success',
  warning: 'dot dot-warning',
  danger: 'dot dot-danger',
  ring: 'dot dot-ring',
  neutral: 'dot',
};

const BADGE_CLASS: Readonly<Record<BadgeTone, string>> = {
  neutral: 'badge',
  success: 'badge badge-success',
  warning: 'badge badge-warning',
  danger: 'badge badge-danger',
  accent: 'badge badge-accent',
  dev: 'badge badge-dev',
};

const SKELETON_WIDTHS: readonly SkeletonRowProps[] = [
  { primary: 'w40', secondary: 'w25' },
  { primary: 'w55', secondary: 'w30' },
  { primary: 'w30', secondary: 'w25' },
  { primary: 'w40', secondary: 'w30' },
];

export function Banner({ tone = 'neutral', icon, title, role, children, actions }: BannerProps) {
  return (
    <div className={BANNER_CLASS[tone]} role={role}>
      {icon === undefined ? null : <Icon name={icon} />}
      <div className="banner-body">
        {title === undefined ? null : <span className="banner-title">{title}</span>}
        {children === undefined ? null : <span>{children}</span>}
      </div>
      {actions === undefined ? null : <div className="actions">{actions}</div>}
    </div>
  );
}

export function LiveRegion({ children }: LiveRegionProps) {
  return <div role="status">{children}</div>;
}

export function DevBanner() {
  const t = useT();
  return (
    <div className="win-dev" role="status">
      <Icon name="triangle-alert" size="sm" />
      <span>{t('app.dev.banner')}</span>
    </div>
  );
}

export function Spinner({ large = false, inline = false }: SpinnerProps) {
  const className = `spinner${large ? ' spinner-lg' : ''}${inline ? ' spinner-inline' : ''}`;
  return <span className={className} aria-hidden="true" />;
}

export function StatusDot({ tone }: StatusDotProps) {
  return <span className={DOT_CLASS[tone]} aria-hidden="true" />;
}

export function Badge({ tone = 'neutral', icon, children }: BadgeProps) {
  return (
    <span className={BADGE_CLASS[tone]}>
      {icon === undefined ? null : <Icon name={icon} size="sm" />}
      {children}
    </span>
  );
}

export function DevBadge() {
  const t = useT();
  return <Badge tone="dev">{t('common.dev.badge')}</Badge>;
}

export function Counter({ count, label, neutral = false }: CounterProps) {
  return (
    <span className={`counter${neutral ? ' counter-neutral' : ''}`}>
      <span aria-hidden="true">{count}</span>
      <span className="visually-hidden">{label}</span>
    </span>
  );
}

export function Chip({ icon, tone, children }: ChipProps) {
  return (
    <span className={`chip${tone === 'warning' ? ' chip-warning' : ''}`}>
      {icon === undefined ? null : <Icon name={icon} />}
      {children}
    </span>
  );
}

export function EmptyState({ icon, title, body, error = false, actions }: EmptyStateProps) {
  return (
    <div className={`empty${error ? ' empty-error' : ''}`}>
      <div className="empty-icon">
        <Icon name={icon} />
      </div>
      <h2>{title}</h2>
      <p>{body}</p>
      {actions === undefined ? null : <div className="actions">{actions}</div>}
    </div>
  );
}

export function SkeletonList({ label }: SkeletonListProps) {
  return (
    <div className="stack skeleton-list" aria-busy="true">
      <p className="visually-hidden" role="status">
        {label}
      </p>
      {SKELETON_WIDTHS.map((widths) => (
        <div className="row" key={`${widths.primary}-${widths.secondary}`}>
          <span className="avatar skeleton-avatar" />
          <div className="stack skeleton-lines">
            <span className={`skeleton skeleton-${widths.primary}`} />
            <span className={`skeleton skeleton-${widths.secondary}`} />
          </div>
        </div>
      ))}
    </div>
  );
}
