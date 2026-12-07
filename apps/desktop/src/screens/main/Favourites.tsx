import { useState } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { partyFromContact } from '../../backend/party';
import { Avatar, Button, EmptyState, Icon } from '../../design';
import { useT } from '../../i18n/react';
import { hrefFor } from '../../router/route';
import { MainFrame } from '../../shell/MainFrame';
import { useCallTarget } from './useCallTarget';

export function Favourites() {
  const t = useT();
  const snapshot = useSnapshot();
  const actions = useActions();
  const target = useCallTarget();
  const [editing, setEditing] = useState(false);
  const favourites = snapshot.contacts.filter((contact) => contact.favourite);

  const toolbar =
    favourites.length === 0 ? null : (
      <Button
        size="sm"
        aria-pressed={editing}
        onClick={() => {
          setEditing((current) => !current);
        }}
      >
        {t('app.favourites.edit')}
      </Button>
    );

  return (
    <MainFrame route="favourites" title={t('app.nav.favourites')} toolbar={toolbar}>
      {favourites.length === 0 ? (
        <EmptyState
          icon="star"
          title={t('app.favourites.empty.title')}
          body={t('app.favourites.empty.body')}
          actions={
            <a className="btn" href={hrefFor('directory')}>
              {t('app.favourites.empty.action')}
            </a>
          }
        />
      ) : (
        <div className="fav-grid">
          {favourites.map((contact) => (
            <div className="fav" key={contact.id}>
              <Avatar name={contact.name} size="lg" />
              <strong>{contact.name}</strong>
              <span>
                {contact.extension === null
                  ? (contact.mobile ?? '')
                  : t('app.directory.ext', { ext: contact.extension })}
              </span>
              <span>
                {contact.shared
                  ? t('app.directory.source.shared')
                  : contact.personal
                    ? t('app.settings.accounts.personal')
                    : (contact.department ?? '')}
              </span>
              <div className="row">
                <Button
                  variant="success"
                  size="sm"
                  icon="phone"
                  disabled={!target.callable()}
                  aria-label={t('app.call_person', { name: contact.name })}
                  onClick={() => {
                    target.call(partyFromContact(contact));
                  }}
                >
                  {t('app.call')}
                </Button>
                <button
                  type="button"
                  className="btn btn-sm btn-icon"
                  aria-label={t('app.favourites.more', { name: contact.name })}
                  onClick={() => {
                    if (editing) {
                      actions.toggleFavourite(contact.id);
                    }
                  }}
                >
                  <Icon name={editing ? 'minus' : 'more'} size="sm" />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </MainFrame>
  );
}
