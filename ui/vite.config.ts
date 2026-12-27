import fs from 'node:fs';
import path from 'node:path';
import { defineConfig, type Plugin } from 'vite';

function tachyonEditionStripPlugin(edition: 'full' | 'light'): Plugin {
  return {
    name: 'tachyon-edition-strip',
    enforce: 'pre',
    transform(code, id) {
      if (edition !== 'light') return null;
      if (!id.endsWith('.ts') && !id.endsWith('.tsx') && !id.endsWith('.js')) {
        return null;
      }
      if (!code.includes('@tachyon-full-only:start')) {
        return null;
      }
      const stripped = code
        .replace(
          /\/\*\s*@tachyon-full-only:start\s*\*\/[\s\S]*?\/\*\s*@tachyon-full-only:end\s*\*\//g,
          '',
        )
        .replace(
          /\/\/\s*@tachyon-full-only:start[^\n]*\n[\s\S]*?\/\/\s*@tachyon-full-only:end[^\n]*/g,
          '',
        );
      return { code: stripped, map: null };
    },
  };
}

export default defineConfig(({ mode }) => {
  const edition: 'full' | 'light' =
    mode === 'light' ||
    (process.env.TACHYON_EDITION || 'full').toLowerCase() === 'light'
      ? 'light'
      : 'full';

  const isNativeUi = process.env.TACHYON_NATIVE_UI === '1';
  const nativeHtmlPath = path.resolve(process.cwd(), 'index-native.html');
  const nativeEntryPath = path.resolve(process.cwd(), 'src/native/main.tsx');
  const nativeInput = isNativeUi
    ? fs.existsSync(nativeHtmlPath)
      ? nativeHtmlPath
      : fs.existsSync(nativeEntryPath)
        ? nativeEntryPath
        : undefined
    : undefined;

  return {
    base: '/',
    plugins: [tachyonEditionStripPlugin(edition)],
    resolve: {
      preserveSymlinks: true,
    },
    define: {
      __TACHYON_EDITION__: JSON.stringify(edition),
      __TACHYON_BUILD_ID__: JSON.stringify(String(Date.now())),
    },
    build: {
      target: 'es2020',
      sourcemap: false,
      cssCodeSplit: true,
      emptyOutDir: true,
      chunkSizeWarningLimit: 4500,
      rollupOptions: {
        ...(nativeInput ? { input: nativeInput } : {}),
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
      include: ['src/runtime/**/*.test.ts', 'src/native/**/*.test.{ts,tsx}'],
      setupFiles: [path.resolve(process.cwd(), 'src/runtime/testSetup.ts')],
    },
  };
});
