import { useEffect, useRef, useState } from 'react';
import type { ChangeEvent } from 'react';
import type { User, UserDetail } from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { AVATAR_ACCEPT, isAvatarDecodeError, resizeAvatar } from '../avatarImage';
import { useAction } from '../hooks/useAction';
import { useAvatarSrc } from '../hooks/useAvatarSrc';
import { t } from '../i18n';
import { Button } from './Button';
import { Avatar } from './Display';
import { Dialog } from './Dialog';
import { ErrorBanner } from './ErrorBanner';
import { Field } from './Field';
import { useToast } from './Toast';

interface RemoveAvatarDialogProps {
  user: User;
  onClose: () => void;
  onDone: (result: UserDetail) => void;
}

function RemoveAvatarDialog({ user, onClose, onDone }: RemoveAvatarDialogProps) {
  const api = useApi();
  const toast = useToast();
  const remove = useAction(async () => api.deleteUserAvatar(user.id));
  const confirm = (): void => {
    void remove.run().then((result) => {
      if (result !== undefined) {
        toast.show(t('console.user.avatar.removed'));
        onDone(result);
      }
    });
  };
  return (
    <Dialog
      role="alertdialog"
      danger
      title={t('console.user.avatar.remove.title', { name: user.display_name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} data-autofocus>
            {t('console.common.cancel')}
          </Button>
          <Button variant="danger" busy={remove.busy} onClick={confirm}>
            {t('console.user.avatar.remove')}
          </Button>
        </>
      }
    >
      <p>{t('console.user.avatar.remove.body')}</p>
      {remove.error === null ? null : (
        <ErrorBanner error={remove.error} title={t('console.user.avatar.remove')} />
      )}
    </Dialog>
  );
}

export interface AvatarControlProps {
  user: User;
  picture: string | undefined;
  onChanged: (picture: string | undefined) => void;
}

export function AvatarControl({ user, picture, onChanged }: AvatarControlProps) {
  const api = useApi();
  const toast = useToast();
  const avatarSrc = useAvatarSrc();
  const fileRef = useRef<HTMLInputElement>(null);
  const [undecodable, setUndecodable] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [refocus, setRefocus] = useState(0);
  const upload = useAction(async (file: File): Promise<UserDetail | null> => {
    try {
      return await api.uploadUserAvatar(user.id, await resizeAvatar(file));
    } catch (error) {
      if (isAvatarDecodeError(error)) {
        return null;
      }
      throw error;
    }
  });

  useEffect(() => {
    if (refocus > 0) {
      fileRef.current?.focus();
    }
  }, [refocus]);

  const choose = (event: ChangeEvent<HTMLInputElement>): void => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (file === undefined) {
      return;
    }
    setUndecodable(false);
    void upload.run(file).then((result) => {
      if (result === null) {
        setUndecodable(true);
      } else if (result !== undefined) {
        toast.show(t('console.user.avatar.saved'));
        onChanged(result.avatar);
      }
    });
  };

  const status = upload.busy
    ? t('console.user.avatar.working')
    : picture === undefined
      ? t('console.user.avatar.none')
      : t('console.user.avatar.set');

  return (
    <div className="avatar-control">
      <Avatar name={user.display_name} size="xl" src={avatarSrc(user.id, picture)} />
      <div className="avatar-control-body">
        <Field
          label={t('console.user.avatar.file')}
          hint={t('console.user.avatar.hint')}
          error={undecodable ? t('console.user.avatar.error.undecodable') : undefined}
        >
          {(ids) => (
            <input
              ref={fileRef}
              id={ids.id}
              type="file"
              className="input"
              accept={AVATAR_ACCEPT}
              disabled={upload.busy}
              aria-describedby={ids.describedBy}
              aria-invalid={ids.invalid ? 'true' : undefined}
              onChange={choose}
            />
          )}
        </Field>
        <p className="hint" role="status">
          {status}
        </p>
        {picture === undefined ? null : (
          <div>
            <Button
              size="sm"
              variant="danger-ghost"
              icon="trash"
              disabled={upload.busy}
              onClick={() => {
                setConfirming(true);
              }}
            >
              {t('console.user.avatar.remove')}
            </Button>
          </div>
        )}
        {upload.error === null ? null : (
          <ErrorBanner error={upload.error} title={t('console.user.avatar.title')} />
        )}
      </div>
      {confirming ? (
        <RemoveAvatarDialog
          user={user}
          onClose={() => {
            setConfirming(false);
          }}
          onDone={(result) => {
            setConfirming(false);
            setRefocus((count) => count + 1);
            onChanged(result.avatar);
          }}
        />
      ) : null}
    </div>
  );
}
