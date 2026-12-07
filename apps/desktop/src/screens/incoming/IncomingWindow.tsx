import { useEffect } from 'react';
import { useActions, useSnapshot } from '../../backend/react';
import { ErrorBanner } from '../../shell/ErrorBanner';
import { IncomingStack } from './IncomingStack';

export function IncomingWindow() {
  const snapshot = useSnapshot();
  const actions = useActions();
  const empty = snapshot.incoming.length === 0;
  const stale = empty && snapshot.error !== null;

  useEffect(() => {
    document.documentElement.classList.add('incoming-route');
    return () => {
      document.documentElement.classList.remove('incoming-route');
    };
  }, []);

  useEffect(() => {
    if (stale) {
      actions.dismissError();
    }
  }, [stale, actions]);

  return (
    <div className="incoming-window">
      <ErrorBanner />
      <IncomingStack standalone />
    </div>
  );
}
