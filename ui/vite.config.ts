import fs from 'node:fs';
import path from 'node:path';
import { defineConfig, type Plugin } from 'vite';

function tachyonEditionStripPlugin(edition: 'full' | 'light'): Plugin {
  return {
    name: 'tachyon-edition-strip',
    enforce: 'pre',
    transform(code, id) {
      if (edition !== 'light') return null;
      const cleanId = id.split('?')[0];
      if (
        !cleanId.endsWith('.ts') &&
        !cleanId.endsWith('.tsx') &&
        !cleanId.endsWith('.js') &&
        !cleanId.endsWith('.css')
      ) {
        return null;
      }
      if (!code.includes('@tachyon-full-only:start')) {
        return null;
      }
      const stripped = code
        .replace(
          /\{\s*\/\*\s*@tachyon-full-only:start\s*\*\/\s*\}[\s\S]*?\{\s*\/\*\s*@tachyon-full-only:end\s*\*\/\s*\}/g,
          '',
        )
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
  const ruDictPath = path.resolve(process.cwd(), 'public/i18n/ru.json');
  const ruDictEmpty =
    !process.env.VITEST && fs.existsSync(ruDictPath)
      ? fs.readFileSync(ruDictPath, 'utf8').trim() === '{}'
      : false;

  return {
    base: '/',
    plugins: [tachyonEditionStripPlugin(edition)],
    resolve: {
      preserveSymlinks: true,
    },
    define: {
      __TACHYON_EDITION__: JSON.stringify(edition),
      __TACHYON_BUILD_ID__: JSON.stringify(String(Date.now())),
      __TACHYON_RU_DICT_EMPTY__: JSON.stringify(ruDictEmpty),
    },
    build: {
      target: 'es2020',
      sourcemap: false,
      cssCodeSplit: true,
      emptyOutDir: true,
      chunkSizeWarningLimit: 4500,
      rollupOptions: {
        output: {
          entryFileNames: 'assets/[name]-[hash].js',
          chunkFileNames: 'assets/[name]-[hash].js',
          assetFileNames: 'assets/[name]-[hash][extname]',
          manualChunks(id) {
            const norm = id.replace(/\\/g, '/');
            if (
              norm.includes('/node_modules/preact/') ||
              norm.includes('/src/api/') ||
              (norm.includes('/src/components/') && !norm.includes('ThemeBuilderModal')) ||
              norm.includes('/src/helpers/') ||
              norm.includes('/src/i18n/') ||
              norm.includes('/src/shell/') ||
              norm.includes('/src/store/') ||
              norm.includes('/src/theme/')
            ) {
              return 'index';
            }
            if (norm.includes('/src/features/routes/')) {
              return 'routes';
            }
            if (
              norm.includes('/src/features/analytics/') &&
              !norm.includes('/src/features/analytics/modals/')
            ) {
              return 'analytics';
            }
            if (norm.includes('/src/features/analytics/modals/')) {
              const base = path.basename(norm);
              if (
                !/^(StrategyFuzzer|FuzzerExtraTabs|FuzzerPathInspectorTab|AiDoctor|AiChat|fuzzerTypes|lanClientsHelper)/.test(
                  base,
                )
              ) {
                return 'analytics-modals';
              }
            }
            if (
              norm.includes('/src/features/settings/') &&
              !norm.includes('TelegramView') &&
              !norm.includes('ServiceWidgets')
            ) {
              return 'settings';
            }
            return undefined;
          },
        },
      },
    },
    test: {
      environment: 'jsdom',
      globals: true,
      include: ['src/**/*.test.{ts,tsx}'],
      setupFiles: [path.resolve(process.cwd(), 'src/testSetup.ts')],
    },
  };
});
