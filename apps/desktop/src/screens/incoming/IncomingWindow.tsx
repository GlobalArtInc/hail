import { useEffect } from 'react';
import { IncomingStack } from './IncomingStack';

export function IncomingWindow() {
  useEffect(() => {
    document.documentElement.classList.add('incoming-route');
    return () => {
      document.documentElement.classList.remove('incoming-route');
    };
  }, []);
  return (
    <div className="incoming-window">
      <IncomingStack />
    </div>
  );
}
