import type { ComponentPropsWithRef, ReactNode } from 'react';
import { Icon } from './Icon';
import type { IconName } from './Icon';
import { Spinner } from './Feedback';

export type ButtonVariant = 'default' | 'primary' | 'danger' | 'success' | 'ghost' | 'danger-ghost';
export type ButtonSize = 'sm' | 'md' | 'lg';

interface ButtonBaseProps extends Omit<ComponentPropsWithRef<'button'>, 'children' | 'className'> {
  readonly variant?: ButtonVariant | undefined;
  readonly size?: ButtonSize | undefined;
  readonly wide?: boolean | undefined;
}

interface ButtonProps extends ButtonBaseProps {
  readonly icon?: IconName | undefined;
  readonly busy?: boolean | undefined;
  readonly children: ReactNode;
}

interface IconButtonProps extends ButtonBaseProps {
  readonly icon: IconName;
  readonly label: string;
}

const VARIANT_CLASS: Readonly<Record<ButtonVariant, string>> = {
  default: '',
  primary: ' btn-primary',
  danger: ' btn-danger',
  success: ' btn-success',
  ghost: ' btn-ghost',
  'danger-ghost': ' btn-danger-ghost',
};

const SIZE_CLASS: Readonly<Record<ButtonSize, string>> = {
  sm: ' btn-sm',
  md: '',
  lg: ' btn-lg',
};

function classes(
  variant: ButtonVariant,
  size: ButtonSize,
  wide: boolean,
  iconOnly: boolean,
): string {
  return `btn${VARIANT_CLASS[variant]}${SIZE_CLASS[size]}${wide ? ' wide' : ''}${iconOnly ? ' btn-icon' : ''}`;
}

export function Button({
  variant = 'default',
  size = 'md',
  wide = false,
  icon,
  busy = false,
  children,
  type = 'button',
  disabled,
  ...rest
}: ButtonProps) {
  return (
    <button
      {...rest}
      type={type}
      className={classes(variant, size, wide, false)}
      disabled={disabled === true || busy}
      aria-busy={busy ? true : undefined}
    >
      {busy ? <Spinner inline /> : null}
      {icon !== undefined && !busy ? <Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} /> : null}
      {children}
    </button>
  );
}

export function IconButton({
  variant = 'ghost',
  size = 'md',
  wide = false,
  icon,
  label,
  type = 'button',
  ...rest
}: IconButtonProps) {
  return (
    <button
      {...rest}
      type={type}
      className={classes(variant, size, wide, true)}
      aria-label={label}
      title={label}
    >
      <Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} />
    </button>
  );
}
