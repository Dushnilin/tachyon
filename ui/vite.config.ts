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
      target: 'es2022',
      sourcemap: false,
      modulePreload: { polyfill: false },
      cssCodeSplit: edition === 'full',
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
              norm.endsWith('/src/main.tsx') ||
              norm.includes('/node_modules/preact/') ||
              norm.includes('/src/api/') ||
              (norm.includes('/src/components/') &&
                !norm.includes('ThemeBuilderModal') &&
                !norm.includes('ThemePickerPanel') &&
                !norm.includes('ThemeModal') &&
                !norm.includes('DashboardLayoutEditor') &&
                !norm.includes('ConfigHistoryModal') &&
                !norm.includes('CommunityListPicker') &&
                !norm.includes('SchemaForm') &&
                !norm.includes('SearchableMultiSelect') &&
                !norm.includes('DynamicList') &&
                !norm.includes('FormRow')) ||
              (norm.includes('/src/helpers/') && !norm.includes('yamlSerialize')) ||
              norm.includes('/src/i18n/') ||
              norm.includes('/src/shell/') ||
              norm.includes('/src/store/') ||
              norm.includes('/src/theme/') ||
              (norm.includes('/src/features/dashboard/') &&
                !norm.includes('DashboardModals') &&
                !norm.includes('DashboardModals') &&
                !norm.includes('SectionAccordion') &&
                !norm.includes('DashboardCustomizeModal') &&
                !norm.includes('PinSitesModal') &&
                !norm.includes('SectionInspectorModal') &&
                !norm.includes('TempOverrideModal'))
            ) {
              return 'index';
            }
            if (
              norm.includes('ThemeBuilderModal') ||
              norm.includes('ThemePickerPanel') ||
              norm.includes('ThemeModal') ||
              norm.includes('DashboardLayoutEditor') ||
              norm.includes('ConfigHistoryModal') ||
              norm.includes('CommunityListPicker') ||
              norm.includes('SchemaForm') ||
              norm.includes('SearchableMultiSelect') ||
              norm.includes('DynamicList') ||
              norm.includes('FormRow') ||
              norm.includes('DashboardModals') ||
              norm.includes('SectionAccordion') ||
              norm.includes('DashboardCustomizeModal') ||
              norm.includes('PinSitesModal') ||
              norm.includes('SectionInspectorModal') ||
              norm.includes('TempOverrideModal') ||
              norm.includes('/src/features/routes/') ||
              norm.includes('/src/features/analytics/') ||
              (norm.includes('/src/features/settings/') &&
                (edition === 'full' ||
                  (!norm.includes('TelegramView') && !norm.includes('ServiceWidgets')))) ||
              (norm.includes('/src/features/wizard/') &&
                (edition === 'full' ||
                  !/\/(InboundWizardSteps|WarpAutoWizardPanel)/.test(norm))) ||
              norm.includes('/src/features/clients/')
            ) {
              return 'panels';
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
