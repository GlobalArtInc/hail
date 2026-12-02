import { useEffect, useEffectEvent, useId, useRef } from 'react';
import type { ReactNode, SyntheticEvent } from 'react';
import { createPortal } from 'react-dom';
import { t } from '../i18n';
import { IconButton } from './Button';
import { Icon } from './Icon';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export interface DialogProps {
  title: string;
  onClose: () => void;
  footer: ReactNode;
  children: ReactNode;
  role?: 'dialog' | 'alertdialog';
  danger?: boolean;
  wide?: boolean;
  showClose?: boolean;
  dismissible?: boolean;
  onSubmit?: () => void;
}

function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (element) => element.getAttribute('aria-hidden') !== 'true',
  );
}

export function Dialog({
  title,
  onClose,
  footer,
  children,
  role = 'dialog',
  danger = false,
  wide = false,
  showClose = role === 'dialog',
  dismissible = true,
  onSubmit,
}: DialogProps) {
  const titleId = useId();
  const bodyId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (dialog === null) {
      return undefined;
    }
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const preferred = dialog.querySelector<HTMLElement>('[data-autofocus]');
    const first = focusables(dialog).find(
      (element) => element.getAttribute('data-close') !== 'true',
    );
    (preferred ?? first ?? dialog).focus();
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      document.body.style.overflow = previousOverflow;
      if (previous?.isConnected === true) {
        previous.focus();
      }
    };
  }, []);

  const closeEvent = useEffectEvent((): void => {
    if (dismissible) {
      onClose();
    }
  });

  useEffect(() => {
    const dialog = dialogRef.current;
    if (dialog === null) {
      return undefined;
    }
    const handleKeyDown = (event: KeyboardEvent): void => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        closeEvent();
        return;
      }
      if (event.key !== 'Tab') {
        return;
      }
      const items = focusables(dialog);
      const first = items[0];
      const last = items[items.length - 1];
      if (first === undefined || last === undefined) {
        event.preventDefault();
        dialog.focus();
        return;
      }
      const active = document.activeElement;
      if (event.shiftKey && (active === first || active === dialog)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };
    dialog.addEventListener('keydown', handleKeyDown);
    return () => {
      dialog.removeEventListener('keydown', handleKeyDown);
    };
  }, []);

  const handleSubmit = (event: SyntheticEvent): void => {
    event.preventDefault();
    onSubmit?.();
  };

  const content = (
    <>
      <div className="dialog-head">
        {danger ? (
          <span className="dialog-icon-danger">
            <Icon name="alert" />
          </span>
        ) : null}
        <h2 id={titleId}>{title}</h2>
        <span className="spacer" />
        {showClose ? (
          <IconButton
            icon="x"
            label={t('console.common.close')}
            onClick={onClose}
            disabled={!dismissible}
            data-close="true"
          />
        ) : null}
      </div>
      <div className="dialog-body" id={bodyId}>
        {children}
      </div>
      <div className="dialog-foot">{footer}</div>
    </>
  );

  return createPortal(
    <div className="backdrop">
      <div
        ref={dialogRef}
        className={wide ? 'dialog dialog-wide' : 'dialog'}
        role={role}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={role === 'alertdialog' ? bodyId : undefined}
        tabIndex={-1}
      >
        {onSubmit === undefined ? (
          content
        ) : (
          <form className="dialog-form" onSubmit={handleSubmit} noValidate>
            {content}
          </form>
        )}
      </div>
    </div>,
    document.body,
  );
}
