import type { ComponentPropsWithoutRef } from 'react';
import { Link } from 'react-router';
import { Icon } from './Icon';
import type { IconName } from './Icon';

export type ButtonVariant = 'default' | 'primary' | 'danger' | 'ghost' | 'danger-ghost' | 'success';
export type ButtonSize = 'sm' | 'md' | 'lg';

function buttonClass(variant: ButtonVariant, size: ButtonSize, extra?: string): string {
  const parts = ['btn'];
  if (variant !== 'default') {
    parts.push(`btn-${variant}`);
  }
  if (size !== 'md') {
    parts.push(`btn-${size}`);
  }
  if (extra !== undefined && extra !== '') {
    parts.push(extra);
  }
  return parts.join(' ');
}

export interface ButtonProps extends ComponentPropsWithoutRef<'button'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  busy?: boolean;
}

export function Button({
  variant = 'default',
  size = 'md',
  icon,
  busy = false,
  className,
  children,
  disabled,
  type = 'button',
  ...rest
}: ButtonProps) {
  return (
    <button
      {...rest}
      type={type}
      className={buttonClass(variant, size, className)}
      disabled={disabled === true || busy}
      aria-busy={busy ? 'true' : undefined}
    >
      {busy ? <span className="spinner spinner-current" aria-hidden="true" /> : null}
      {icon !== undefined && !busy ? <Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} /> : null}
      {children}
    </button>
  );
}

export interface IconButtonProps extends Omit<ComponentPropsWithoutRef<'button'>, 'children'> {
  icon: IconName;
  label: string;
  size?: ButtonSize;
}

export function IconButton({
  icon,
  label,
  size = 'sm',
  className,
  type = 'button',
  ...rest
}: IconButtonProps) {
  return (
    <button
      {...rest}
      type={type}
      className={buttonClass('ghost', size, ['btn-icon', className].filter(Boolean).join(' '))}
      aria-label={label}
      title={label}
    >
      <Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} />
    </button>
  );
}

export interface LinkButtonProps extends Omit<ComponentPropsWithoutRef<typeof Link>, 'className'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  className?: string;
}

export function LinkButton({
  variant = 'default',
  size = 'md',
  icon,
  className,
  children,
  ...rest
}: LinkButtonProps) {
  return (
    <Link {...rest} className={buttonClass(variant, size, className)}>
      {icon !== undefined ? <Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} /> : null}
      {children}
    </Link>
  );
}
