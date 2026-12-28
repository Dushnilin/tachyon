import path from 'node:path';
import { defineConfig, type Plugin } from 'vite';
import { tachyonI18nExtractPlugin } from './scripts/i18nExtractPlugin';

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
  return {
    base: '/',
    plugins: [tachyonEditionStripPlugin(edition), tachyonI18nExtractPlugin()],
    resolve: {
      preserveSymlinks: true,
    },
    define: {
      __TACHYON_EDITION__: JSON.stringify(edition),
      __TACHYON_BUILD_ID__: JSON.stringify(String(Date.now())),
      __TACHYON_RU_DICT_EMPTY__: JSON.stringify(false),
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
              (norm.includes('/src/components/') &&
                !norm.includes('ThemeBuilderModal') &&
                !norm.includes('ThemeModal') &&
                !norm.includes('ConfigHistoryModal')) ||
              norm.includes('/src/helpers/') ||
              norm.includes('/src/i18n/') ||
              norm.includes('/src/shell/') ||
              norm.includes('/src/store/') ||
              norm.includes('/src/theme/')
            ) {
              return 'index';
            }
            if (
              norm.includes('ThemeBuilderModal') ||
              norm.includes('ThemeModal') ||
              norm.includes('ConfigHistoryModal')
            ) {
              return 'shell-modals';
            }
            if (
              norm.includes('DashboardCustomizeModal') ||
              norm.includes('PinSitesModal') ||
              norm.includes('SectionInspectorModal') ||
              norm.includes('TempOverrideModal')
            ) {
              return 'dashboard-modals';
            }
            if (norm.includes('/src/features/routes/')) {
              return 'routes';
            }
            if (norm.includes('/src/features/analytics/modals/')) {
              const base = path.basename(norm);
              if (
                edition === 'full' &&
                /^(StrategyFuzzer|FuzzerExtraTabs|FuzzerPathInspectorTab|AiDoctor|AiChat|fuzzerTypes|lanClientsHelper)/.test(
                  base,
                )
              ) {
                return 'analytics-full';
              }
              return 'analytics';
            }
            if (norm.includes('/src/features/analytics/')) {
              return 'analytics';
            }
            if (
              norm.includes('/src/features/settings/') &&
              (edition === 'full' ||
                (!norm.includes('TelegramView') && !norm.includes('ServiceWidgets')))
            ) {
              return 'settings';
            }
            if (norm.includes('/src/features/wizard/')) {
              const base = path.basename(norm);
              if (/^(InboundWizardSteps|WarpAutoWizardPanel)/.test(base)) {
                return edition === 'full' ? 'wizard-full' : undefined;
              }
              return 'wizard';
            }
            if (edition === 'full' && norm.includes('/src/features/clients/')) {
              const base = path.basename(norm);
              if (
                /^(ServersView|ServerModal|ServerShareModal|ProfilesView|SchedulesView|GuestModeView)/.test(
                  base,
                )
              ) {
                return 'clients-full';
              }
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
