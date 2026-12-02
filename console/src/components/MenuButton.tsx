import { Fragment, useEffect, useId, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { Link } from 'react-router';
import { Icon } from './Icon';
import type { IconName } from './Icon';

export interface MenuItem {
  id: string;
  label: string;
  icon?: IconName;
  onSelect?: () => void;
  to?: string;
  danger?: boolean;
  disabled?: boolean;
  separatorBefore?: boolean;
}

export interface MenuButtonProps {
  label: string;
  triggerLabel?: string | undefined;
  trigger: ReactNode;
  items: readonly MenuItem[];
  header?: ReactNode;
  triggerClassName: string;
  wrapperClassName: string;
}

export function MenuButton({
  label,
  triggerLabel,
  trigger,
  items,
  header,
  triggerClassName,
  wrapperClassName,
}: MenuButtonProps) {
  const [open, setOpen] = useState(false);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) {
      return undefined;
    }
    const close = (event: MouseEvent): void => {
      if (
        wrapperRef.current !== null &&
        event.target instanceof Node &&
        !wrapperRef.current.contains(event.target)
      ) {
        setOpen(false);
      }
    };
    document.addEventListener('mousedown', close);
    const first = wrapperRef.current?.querySelector<HTMLElement>(
      '[role="menuitem"]:not([disabled])',
    );
    first?.focus();
    return () => {
      document.removeEventListener('mousedown', close);
    };
  }, [open]);

  const menuItems = (): HTMLElement[] => [
    ...(wrapperRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])') ??
      []),
  ];

  const handleMenuKey = (event: KeyboardEvent<HTMLDivElement>): void => {
    const elements = menuItems();
    const index = elements.findIndex((element) => element === document.activeElement);
    if (event.key === 'Escape') {
      event.preventDefault();
      setOpen(false);
      buttonRef.current?.focus();
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      elements[(index + 1) % elements.length]?.focus();
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      elements[(index - 1 + elements.length) % elements.length]?.focus();
    } else if (event.key === 'Home') {
      event.preventDefault();
      elements[0]?.focus();
    } else if (event.key === 'End') {
      event.preventDefault();
      elements[elements.length - 1]?.focus();
    } else if (event.key === 'Tab') {
      setOpen(false);
    }
  };

  return (
    <div className={wrapperClassName} ref={wrapperRef}>
      <button
        ref={buttonRef}
        type="button"
        className={triggerClassName}
        aria-label={triggerLabel ?? label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => {
          setOpen((current) => !current);
        }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown' && !open) {
            event.preventDefault();
            setOpen(true);
          }
        }}
      >
        {trigger}
      </button>
      {open ? (
        <div className="menu-pop" id={menuId}>
          {header}
          <div role="menu" aria-label={label} tabIndex={-1} onKeyDown={handleMenuKey}>
            {items.map((item) => {
              const className = item.danger === true ? 'danger-item' : undefined;
              const content = (
                <>
                  {item.icon === undefined ? null : <Icon name={item.icon} />}
                  <span>{item.label}</span>
                </>
              );
              const separator =
                item.separatorBefore === true ? <hr key={`${item.id}-sep`} /> : null;
              if (item.to !== undefined) {
                return (
                  <Fragment key={item.id}>
                    {separator}
                    <Link
                      to={item.to}
                      role="menuitem"
                      className={className}
                      onClick={() => {
                        setOpen(false);
                      }}
                    >
                      {content}
                    </Link>
                  </Fragment>
                );
              }
              return (
                <Fragment key={item.id}>
                  {separator}
                  <button
                    type="button"
                    role="menuitem"
                    className={className}
                    disabled={item.disabled === true}
                    onClick={() => {
                      setOpen(false);
                      buttonRef.current?.focus();
                      item.onSelect?.();
                    }}
                  >
                    {content}
                  </button>
                </Fragment>
              );
            })}
          </div>
        </div>
      ) : null}
    </div>
  );
}
