import preact from '@preact/preset-vite';
import { defineConfig } from 'vite';

export default defineConfig(({ mode }) => {
  const edition =
    mode === 'light' ||
    (process.env.TACHYON_EDITION || 'full').toLowerCase() === 'light'
      ? 'light'
      : 'full';

  return {
    base: '/v2/',
    plugins: [preact()],
    resolve: {
      preserveSymlinks: true,
    },
    define: {
      __TACHYON_EDITION__: JSON.stringify(edition),
    },
    build: {
      target: 'es2020',
      sourcemap: false,
      cssCodeSplit: true,
      emptyOutDir: true,
      rollupOptions: {
        output: {
          entryFileNames: 'assets/[name]-[hash].js',
          chunkFileNames: 'assets/[name]-[hash].js',
          assetFileNames: 'assets/[name]-[hash][extname]',
        },
      },
    },
    test: {
      environment: 'jsdom',
      globals: true,
    },
  };
});
