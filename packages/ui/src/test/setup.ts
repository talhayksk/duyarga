import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

afterEach(() => {
  cleanup();
  // Restore the default online state after tests that simulate offline mode.
  delete (window.navigator as { onLine?: boolean }).onLine;
});
