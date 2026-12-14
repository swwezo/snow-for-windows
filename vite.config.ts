import { defineConfig } from 'vite';

export default defineConfig({
  base: './',
  publicDir: false,
  clearScreen: false,
  server: { port: 1421, strictPort: true, host: '127.0.0.1' },
  build: { target: 'es2022', outDir: 'dist', emptyOutDir: true },
});
