import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { UiMode } from '../api/types';
import { tr } from '../i18n';
import type { NavItemDef, NavKey } from '../shell/navConfig';
import { BUILTIN_THEMES } from '../theme/catalog';
import { IconSearch } from './Icons';
import { applyAndBroadcastTheme } from './ThemeModal';

export interface CommandPaletteItem {
  id: string;
  group: string;
  title: string;
  subtitle: string;
  badge: string;
  keywords: string;
  run: () => void;
}

export interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  navItems: readonly NavItemDef[];
  onNavigate: (key: NavKey) => void;
  onOpenWizard?: () => void;
  onOpenHistory?: () => void;
  onOpenThemes?: () => void;
  uiMode: UiMode;
  onSetUiMode: (mode: UiMode) => void;
  layoutWidth: 'compact' | 'full';
  onSetLayoutWidth: (width: 'compact' | 'full') => void;
  onRestartService?: () => void;
}

export function CommandPalette({
  open,
  onClose,
  navItems,
  onNavigate,
  onOpenWizard,
  onOpenHistory,
  onOpenThemes,
  uiMode,
  onSetUiMode,
  layoutWidth,
  onSetLayoutWidth,
  onRestartService,
}: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [selectedIdx, setSelectedIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);

  const items = useMemo<CommandPaletteItem[]>(() => {
    const out: CommandPaletteItem[] = [];
    const quickGroup = tr('Быстрые действия', 'Quick Actions');

    if (onOpenWizard) {
      out.push({
        id: 'act:wizard',
        group: quickGroup,
        title: tr('Мастер настройки подключения', 'Connection Setup Wizard'),
        subtitle: tr(
          'Добавить подписку, прокси-ссылку, туннель или сервер по шагам',
          'Add subscription, proxy link, tunnel or server step by step',
        ),
        badge: tr('Мастер', 'Wizard'),
        keywords: 'wizard setup connection vless awg подключение',
        run: onOpenWizard,
      });
    }

    if (onOpenHistory) {
      out.push({
        id: 'act:history',
        group: quickGroup,
        title: tr(
          'История конфигураций и откат',
          'Configuration History & Rollback',
        ),
        subtitle: tr(
          'Просмотр несохранённых изменений и точек восстановления',
          'Review unsaved changes and restore points',
        ),
        badge: tr('История', 'History'),
        keywords: 'history rollback lkg snapshot история откат',
        run: onOpenHistory,
      });
    }

    const nextMode: UiMode = uiMode === 'simple' ? 'advanced' : 'simple';
    out.push({
      id: 'act:ui-mode',
      group: quickGroup,
      title:
        nextMode === 'advanced'
          ? tr('Включить расширенный режим', 'Switch to Advanced Mode')
          : tr('Включить обычный режим', 'Switch to Simple Mode'),
      subtitle: tr(
        'Переключение детализации параметров в формах и настройках',
        'Toggle detailed form parameters',
      ),
      badge:
        nextMode === 'advanced'
          ? tr('Расшир.', 'Advanced')
          : tr('Обычный', 'Simple'),
      keywords: 'mode simple advanced режим',
      run: () => onSetUiMode(nextMode),
    });

    const nextWidth = layoutWidth === 'compact' ? 'full' : 'compact';
    out.push({
      id: 'act:layout-width',
      group: quickGroup,
      title:
        nextWidth === 'compact'
          ? tr(
              'Включить компактную ширину (1360px)',
              'Use Compact Layout (1360px)',
            )
          : tr('Растянуть интерфейс на всю ширину', 'Use Full Width Layout'),
      subtitle: tr(
        'Центрированный компактный макет или полноэкранная ширина',
        'Centered compact container or full-bleed viewport width',
      ),
      badge: nextWidth === 'compact' ? '1360px' : '100%',
      keywords: 'width compact full layout ширина',
      run: () => onSetLayoutWidth(nextWidth),
    });

    if (onOpenThemes) {
      out.push({
        id: 'act:themes',
        group: quickGroup,
        title: tr('Оформление, шрифты и темы', 'Appearance, Fonts & Themes'),
        subtitle: tr(
          'Выбор из 18 цветовых тем, шрифтов и размера интерфейса',
          'Choose among 18 color themes, fonts and interface scale',
        ),
        badge: tr('Тема', 'Theme'),
        keywords: 'theme palette color font тема цвет шрифт',
        run: onOpenThemes,
      });
    }

    if (onRestartService) {
      out.push({
        id: 'act:restart',
        group: quickGroup,
        title: tr('Перезапустить службу Tachyon', 'Restart Tachyon Service'),
        subtitle: tr(
          'Перезапуск основного сервиса маршрутизации',
          'Restart the core routing service',
        ),
        badge: tr('Служба', 'Service'),
        keywords: 'restart reload перезапуск',
        run: onRestartService,
      });
    }

    const navGroup = tr('Разделы и настройки', 'Sections & Settings');
    for (const nav of navItems) {
      out.push({
        id: `nav:${nav.key}`,
        group: navGroup,
        title: tr(nav.labelRu, nav.labelEn),
        subtitle: tr(nav.subtitleRu, nav.subtitleEn),
        badge: tr('Раздел', 'Tab'),
        keywords: `${nav.key} ${nav.labelRu} ${nav.labelEn}`,
        run: () => onNavigate(nav.key),
      });
    }

    const themeGroup = tr('Цветовые темы', 'Color Themes');
    for (const theme of BUILTIN_THEMES) {
      out.push({
        id: `theme:${theme.id}`,
        group: themeGroup,
        title: theme.name,
        subtitle:
          theme.scheme === 'light'
            ? tr('Светлая тема оформления', 'Light color theme')
            : tr('Тёмная тема оформления', 'Dark color theme'),
        badge:
          theme.scheme === 'light'
            ? tr('Светлая', 'Light')
            : tr('Тёмная', 'Dark'),
        keywords: `theme тема ${theme.id} ${theme.name} ${theme.scheme}`,
        run: () => {
          void applyAndBroadcastTheme({ mode: 'manual', themeId: theme.id });
        },
      });
    }

    const q = query.trim().toLowerCase();
    if (!q) return out;
    return out.filter((item) => {
      const hay = `${item.title} ${item.subtitle} ${item.group} ${item.keywords}`.toLowerCase();
      return hay.includes(q);
    });
  }, [
    query,
    navItems,
    uiMode,
    layoutWidth,
    onOpenWizard,
    onOpenHistory,
    onOpenThemes,
    onSetUiMode,
    onSetLayoutWidth,
    onRestartService,
    onNavigate,
  ]);

  useEffect(() => {
    if (!open) return;
    prevFocusRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    setQuery('');
    setSelectedIdx(0);
    queueMicrotask(() => {
      inputRef.current?.focus();
    });
    return () => {
      prevFocusRef.current?.focus?.();
      prevFocusRef.current = null;
    };
  }, [open]);

  useEffect(() => {
    if (selectedIdx >= items.length) {
      setSelectedIdx(Math.max(0, items.length - 1));
    }
  }, [items.length, selectedIdx]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault();
        onClose();
        return;
      }
      if (ev.key === 'ArrowDown') {
        ev.preventDefault();
        setSelectedIdx((idx) => (items.length ? (idx + 1) % items.length : 0));
        return;
      }
      if (ev.key === 'ArrowUp') {
        ev.preventDefault();
        setSelectedIdx((idx) =>
          items.length ? (idx - 1 + items.length) % items.length : 0,
        );
        return;
      }
      if (ev.key === 'Enter' && items[selectedIdx]) {
        ev.preventDefault();
        const chosen = items[selectedIdx];
        onClose();
        chosen.run();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, items, selectedIdx, onClose]);

  if (!open) return null;

  let lastGroup = '';

  return (
    <div
      class="tachyon-cmdk-overlay"
      role="presentation"
      onClick={(ev) => {
        if (ev.target === ev.currentTarget) onClose();
      }}
    >
      <div
        class="tachyon-cmdk-box"
        role="dialog"
        aria-modal="true"
        aria-label={tr('Быстрый поиск и команды', 'Quick search and commands')}
      >
        <div class="tachyon-cmdk-header">
          <IconSearch size={15} className="ty-subtle" />
          <input
            ref={inputRef}
            type="text"
            class="tachyon-cmdk-input"
            value={query}
            placeholder={tr(
              'Поиск разделов, действий и тем...',
              'Search sections, actions and themes...',
            )}
            onInput={(ev) => {
              setQuery((ev.currentTarget as HTMLInputElement).value);
              setSelectedIdx(0);
            }}
          />
          <button
            type="button"
            class="tachyon-cmdk-kbd"
            onClick={onClose}
            aria-label={tr('Закрыть поиск', 'Close search')}
          >
            Esc
          </button>
        </div>

        <div class="tachyon-cmdk-list" role="listbox">
          {items.length === 0 ? (
            <div class="tachyon-cmdk-empty">
              {tr('Ничего не найдено', 'No matching results')}
            </div>
          ) : (
            items.map((item, idx) => {
              const showGroup = item.group !== lastGroup;
              lastGroup = item.group;
              return (
                <div key={item.id}>
                  {showGroup && (
                    <div class="tachyon-cmdk-group">{item.group}</div>
                  )}
                  <button
                    type="button"
                    role="option"
                    aria-selected={idx === selectedIdx}
                    class={`tachyon-cmdk-item${idx === selectedIdx ? ' is-selected' : ''}`}
                    onMouseEnter={() => setSelectedIdx(idx)}
                    onClick={() => {
                      onClose();
                      item.run();
                    }}
                  >
                    <div class="tachyon-cmdk-item__body">
                      <span class="tachyon-cmdk-item__title">{item.title}</span>
                      <span class="tachyon-cmdk-item__sub">{item.subtitle}</span>
                    </div>
                    <span class="tachyon-cmdk-item__badge">{item.badge}</span>
                  </button>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
