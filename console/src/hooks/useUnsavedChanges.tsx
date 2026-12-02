import { useCallback, useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { useBlocker } from 'react-router';
import type { BlockerFunction } from 'react-router';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { t } from '../i18n';

export interface UnsavedChanges {
  allowNavigation: () => void;
  dialog: ReactNode;
}

export function useUnsavedChanges(dirty: boolean): UnsavedChanges {
  const allowed = useRef(false);
  const shouldBlock = useCallback<BlockerFunction>(
    ({ currentLocation, nextLocation }) =>
      dirty &&
      !allowed.current &&
      (currentLocation.pathname !== nextLocation.pathname ||
        currentLocation.search !== nextLocation.search),
    [dirty],
  );
  const blocker = useBlocker(shouldBlock);

  useEffect(() => {
    if (!dirty) {
      return undefined;
    }
    const warn = (event: BeforeUnloadEvent): void => {
      event.preventDefault();
    };
    window.addEventListener('beforeunload', warn);
    return () => {
      window.removeEventListener('beforeunload', warn);
    };
  }, [dirty]);

  const allowNavigation = useCallback(() => {
    allowed.current = true;
  }, []);

  const dialog =
    blocker.state === 'blocked' ? (
      <Dialog
        role="alertdialog"
        title={t('console.unsaved.title')}
        onClose={() => {
          blocker.reset();
        }}
        footer={
          <>
            <Button
              onClick={() => {
                blocker.reset();
              }}
              data-autofocus
            >
              {t('console.unsaved.stay')}
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                blocker.proceed();
              }}
            >
              {t('console.unsaved.leave')}
            </Button>
          </>
        }
      >
        <p>{t('console.unsaved.body')}</p>
      </Dialog>
    ) : null;

  return { allowNavigation, dialog };
}
