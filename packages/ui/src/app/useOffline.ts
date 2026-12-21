/**
 * UI-side connectivity flag for the offline notes (UX E-04/E-14/E-15).
 * The build-pass core contract has no connectivity field, so the UI derives it
 * from `navigator.onLine` plus the window `online` / `offline` events.
 */
import { useEffect, useState } from 'react';

function readOffline(): boolean {
  return typeof navigator !== 'undefined' && navigator.onLine === false;
}

export function useOffline(): boolean {
  const [offline, setOffline] = useState<boolean>(readOffline);

  useEffect(() => {
    const handleOnline = () => setOffline(false);
    const handleOffline = () => setOffline(true);
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, []);

  return offline;
}
