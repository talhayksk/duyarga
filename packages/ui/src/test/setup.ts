import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

// jsdom's matchMedia evaluates `(max-width: 1199px)` against its fixed 1024 px
// viewport and reports matches=true for every query. The UI treats jsdom as
// the desktop layout by default; responsive tests that need the narrow layout
// stub `window.matchMedia` themselves.
const nativeMatchMedia =
  typeof window.matchMedia === 'function' ? window.matchMedia.bind(window) : null;

function desktopMediaQueryList(query: string): MediaQueryList {
  return {
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => false,
  } as unknown as MediaQueryList;
}

window.matchMedia = ((query: string) => {
  if (query === '(max-width: 1199px)') return desktopMediaQueryList(query);
  return nativeMatchMedia ? nativeMatchMedia(query) : desktopMediaQueryList(query);
}) as typeof window.matchMedia;

afterEach(() => {
  cleanup();
  // Restore the default online state after tests that simulate offline mode.
  delete (window.navigator as { onLine?: boolean }).onLine;
});
