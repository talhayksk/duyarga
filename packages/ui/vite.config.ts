import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

// Tauri loads the production build from ../dist relative to the Tauri config;
// base './' keeps asset URLs relative so HashRouter + file-based loading works.
export default defineConfig({
  base: './',
  plugins: [react()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
  },
  server: {
    port: 5173,
    strictPort: false,
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    css: false,
    restoreMocks: true,
  },
});
