import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { showToast } from '../store/toastStore';
import type { TachyonThemeDefinition } from './catalog';
import {
  loadThemeConfig,
  resolveActiveTheme,
  saveThemeConfig,
  type ThemeConfig,
} from './engine';

type ThemeListener = (theme: TachyonThemeDefinition) => void;
const themeListeners = new Set<ThemeListener>();

export function getActiveThemeDef(
  cfg: ThemeConfig = loadThemeConfig(),
): TachyonThemeDefinition {
  return resolveActiveTheme(cfg);
}

export function subscribeActiveTheme(listener: ThemeListener): () => void {
  themeListeners.add(listener);
  return () => {
    themeListeners.delete(listener);
  };
}

export function useActiveTheme(): TachyonThemeDefinition {
  const [theme, setTheme] = useState<TachyonThemeDefinition>(() =>
    getActiveThemeDef(),
  );
  useEffect(() => {
    setTheme(getActiveThemeDef());
    return subscribeActiveTheme((next) => setTheme(next));
  }, []);
  return theme;
}

export function applyAndBroadcastTheme(
  patch: Partial<ThemeConfig>,
): Promise<ThemeConfig> {
  const promise = saveThemeConfig(patch);
  const nextCfg = { ...loadThemeConfig(), ...patch };
  const nextTheme = getActiveThemeDef(nextCfg);
  for (const listener of themeListeners) {
    listener(nextTheme);
  }
  return promise.then((saved) => {
    const resolved = getActiveThemeDef(saved);
    for (const listener of themeListeners) {
      listener(resolved);
    }
    return saved;
  });
}

export function openThemeBuilderLazy(opts?: {
  editingTheme?: TachyonThemeDefinition | null;
  openJsonInitially?: boolean;
  onChanged?: () => void;
}): void {
  void import('../components/ThemeBuilderModal')
    .then((mod) => {
      mod.openThemeBuilderModal({
        editingTheme: opts?.editingTheme,
        openJsonInitially: opts?.openJsonInitially,
        onSaved: () => opts?.onChanged?.(),
        onDeleted: () => opts?.onChanged?.(),
      });
    })
    .catch(() => {
      showToast(
        tr('Не удалось открыть конструктор тем', 'Failed to open theme builder'),
        'error',
      );
    });
}

export function openThemeModalLazy(): void {
  void import('../components/ThemeModal')
    .then((mod) => {
      mod.openThemeModal();
    })
    .catch(() => {
      showToast(
        tr('Не удалось открыть выбор тем', 'Failed to open theme selector'),
        'error',
      );
    });
}
