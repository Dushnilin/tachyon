import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../api/endpoints';
import type { RuntimeSectionStateResponse, StoreSnapshot, UiMode } from '../api/types';
import { tr } from '../i18n';
import type { NavItemDef, NavKey } from '../shell/navConfig';
import { BUILTIN_THEMES, loadCustomThemes } from '../theme/catalog';
import { IconSearch } from './Icons';
import { applyAndBroadcastTheme, useActiveTheme } from '../theme/activeTheme';
import {
  isHolidayActive,
  openHolidayFeature,
  openHolidayLauncher,
  setHolidayMode,
  triggerHolidayBlizzard,
  triggerHolidayFireworks,
} from '../theme/holiday';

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
  onOpenThemeBuilder?: () => void;
  store?: StoreSnapshot | null;
  runtimeState?: RuntimeSectionStateResponse | null;
  ecoActive?: boolean;
  onToggleEco?: () => void;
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
  onOpenThemeBuilder,
  store,
  runtimeState,
  ecoActive,
  onToggleEco,
  uiMode,
  onSetUiMode,
  layoutWidth,
  onSetLayoutWidth,
  onRestartService,
}: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [fetchedRuntime, setFetchedRuntime] =
    useState<RuntimeSectionStateResponse | null>(null);
  const activeTheme = useActiveTheme();
  const inputRef = useRef<HTMLInputElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);
  const executedActionRef = useRef(false);
  const overlayDownRef = useRef(false);

  useEffect(() => {
    if (!open || runtimeState) return;
    let alive = true;
    endpoints.runtime
      .sectionState()
      .then((res) => {
        if (alive && res) setFetchedRuntime(res);
      })
      .catch(() => {
        // Optional runtime snapshot should not break command search.
      });
    return () => {
      alive = false;
    };
  }, [open, runtimeState]);

  const effectiveRuntime = runtimeState ?? fetchedRuntime;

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
          'Выбор из 19 цветовых тем, шрифтов и размера интерфейса',
          'Choose among 19 color themes, fonts and interface scale',
        ),
        badge: tr('Тема', 'Theme'),
        keywords: 'theme palette color font тема цвет шрифт',
        run: onOpenThemes,
      });
    }

    if (onOpenThemeBuilder) {
      out.push({
        id: 'act:theme-builder',
        group: quickGroup,
        title: tr(
          'Создать свою тему / Импорт JSON',
          'Create Custom Theme / Import JSON',
        ),
        subtitle: tr(
          '12 цветовых токенов, живой предпросмотр и импорт JSON/JSONC',
          '12 color tokens, live preview and JSON/JSONC import',
        ),
        badge: tr('Палитра', 'Builder'),
        keywords: 'custom theme builder json import конструктор тема палитра',
        run: onOpenThemeBuilder,
      });
    }

    if (onToggleEco) {
      out.push({
        id: 'act:eco-mode',
        group: quickGroup,
        title: ecoActive
          ? tr('Выключить эко-режим (Lite)', 'Disable Eco Mode (Lite)')
          : tr('Включить эко-режим (Lite)', 'Enable Eco Mode (Lite)'),
        subtitle: tr(
          'Экономия RAM/CPU на роутере за счёт снижения фоновых проверок',
          'Reduce router RAM/CPU usage by lowering background checks',
        ),
        badge: ecoActive ? tr('Вкл', 'On') : tr('Выкл', 'Off'),
        keywords: 'eco lite mode эко экономия ram cpu',
        run: onToggleEco,
      });
    }

    if (navItems.some((n) => n.key === 'settings:navigation')) {
      out.push({
        id: 'act:panel-auth',
        group: quickGroup,
        title: tr('Авторизация и пароль панели', 'Panel Login & Password'),
        subtitle: tr(
          'Переключение режима входа (LuCI / свой пароль) и смена пароля',
          'Switch login mode (LuCI / custom password) and change credentials',
        ),
        badge: tr('Вход', 'Auth'),
        keywords: 'auth login password вход пароль авторизация',
        run: () => onNavigate('settings:navigation'),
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

    const runtimeGroup = tr(
      'Секции и узлы (Runtime)',
      'Routing Sections & Live Nodes',
    );
    const rtSections = Array.isArray(effectiveRuntime?.sections)
      ? (effectiveRuntime?.sections as Array<Record<string, unknown>>)
      : [];
    const seenRt = new Set<string>();
    for (const grp of rtSections) {
      if (!grp || typeof grp !== 'object') continue;
      const grpCode = String(grp.code ?? grp.id ?? grp.section ?? '').trim();
      const grpTitle = String(grp.displayName ?? grp.label ?? grp.sectionName ?? grpCode).trim();
      if (!grpTitle) continue;
      const grpKey = `rt-grp:${grpCode || grpTitle}`;
      if (!seenRt.has(grpKey)) {
        seenRt.add(grpKey);
        out.push({
          id: grpKey,
          group: runtimeGroup,
          title: grpTitle,
          subtitle: tr('Активная секция маршрутизации', 'Live routing section'),
          badge: String(grp.action ?? 'route'),
          keywords: `runtime ${grpCode} ${grpTitle}`,
          run: () => onNavigate('dashboard'),
        });
      }
      const outbounds = Array.isArray(grp.outbounds)
        ? (grp.outbounds as Array<Record<string, unknown>>)
        : [];
      for (const ob of outbounds) {
        if (!ob || typeof ob !== 'object') continue;
        const obCode = String(ob.code ?? ob.tag ?? ob.id ?? '').trim();
        const obTitle = String(ob.displayName ?? ob.label ?? ob.name ?? obCode).trim();
        if (!obTitle) continue;
        const obKey = `rt-ob:${obCode || obTitle}:${grpCode}`;
        if (seenRt.has(obKey)) continue;
        seenRt.add(obKey);
        const latency = Number(ob.latency ?? ob.delay_ms ?? ob.delay ?? 0);
        const latText = Number.isFinite(latency) && latency > 0 ? `${Math.round(latency)} ms` : '';
        const selected = Boolean(ob.selected || ob.active);
        out.push({
          id: obKey,
          group: runtimeGroup,
          title: obTitle,
          subtitle: [
            grpTitle,
            ob.sourceName ? String(ob.sourceName) : '',
            selected ? tr('выбран сейчас', 'selected') : '',
          ]
            .filter(Boolean)
            .join(' · '),
          badge: latText || String(ob.type ?? ob.protocol ?? 'node'),
          keywords: `runtime node ping ${obCode} ${obTitle} ${String(ob.sourceName ?? '')}`,
          run: () => onNavigate('dashboard'),
        });
      }
    }

    if (store) {
      const entityGroup = tr('Объекты конфигурации', 'Configured Objects');
      const pushEntities = (
        arr: unknown,
        prefix: string,
        navKey: NavKey,
        badgeRu: string,
        badgeEn: string,
        kw: string,
      ) => {
        if (!Array.isArray(arr) || !navItems.some((n) => n.key === navKey)) return;
        for (const entry of arr) {
          if (!entry || typeof entry !== 'object') continue;
          const rec = entry as Record<string, unknown>;
          const id = String(rec.id ?? rec.name ?? '').trim();
          const label = String(rec.label ?? rec.name ?? rec.title ?? id).trim();
          if (!id && !label) continue;
          const sub = String(
            rec.type ?? rec.action ?? rec.protocol ?? rec.strategy ?? rec.url ?? id,
          ).trim();
          out.push({
            id: `${prefix}:${id || label}`,
            group: entityGroup,
            title: label || id,
            subtitle: sub || id,
            badge: tr(badgeRu, badgeEn),
            keywords: `${kw} ${id} ${label} ${sub}`,
            run: () => onNavigate(navKey),
          });
        }
      };

      pushEntities(store.sections, 'sec', 'section:sections', 'Секция', 'Section', 'section секция маршрут');
      pushEntities(
        store.outbound_sources ?? store.sources,
        'src',
        'section:outbounds',
        'Узел',
        'Source',
        'source outbound node subscription подписка узел',
      );
      pushEntities(store.balancers, 'bal', 'section:balancers', 'Баланс.', 'Balancer', 'balancer балансировщик');
      pushEntities(store.conditions, 'cond', 'section:conditions', 'Условие', 'Condition', 'condition условие правило');
      /* @tachyon-full-only:start */
      pushEntities(store.servers, 'srv', 'server', 'Сервер', 'Inbound', 'server inbound сервер');
      pushEntities(store.profiles, 'prof', 'profile', 'Профиль', 'Profile', 'profile профиль');
      pushEntities(store.schedules, 'sch', 'schedule', 'Расписание', 'Schedule', 'schedule расписание');
      /* @tachyon-full-only:end */
    }

    const themeGroup = tr('Цветовые темы', 'Color Themes');
    const allThemes = [...loadCustomThemes(), ...BUILTIN_THEMES];
    for (const theme of allThemes) {
      const isCurrent = theme.id === activeTheme.id;
      out.push({
        id: `theme:${theme.id}`,
        group: themeGroup,
        title: theme.name,
        subtitle:
          theme.scheme === 'light'
            ? tr('Светлая тема оформления', 'Light color theme')
            : tr('Тёмная тема оформления', 'Dark color theme'),
        badge: isCurrent
          ? tr('Активна', 'Active')
          : theme.scheme === 'light'
            ? tr('Светлая', 'Light')
            : tr('Тёмная', 'Dark'),
        keywords: `theme тема ${theme.id} ${theme.name} ${theme.scheme}${isCurrent ? ' active активна' : ''}`,
        run: () => {
          void applyAndBroadcastTheme({ mode: 'manual', themeId: theme.id });
        },
      });
    }

    const q = query.trim().toLowerCase();
    const filtered = !q
      ? out
      : out.filter((item) => {
          const hay = `${item.title} ${item.subtitle} ${item.group} ${item.keywords}`.toLowerCase();
          return hay.includes(q);
        });

    if (q.length > 0) {
      const holidayGroup = tr('Праздничные эффекты', 'Holiday Effects');
      if (/snow|снег|метель|blizzard/i.test(q)) {
        filtered.push({
          id: 'holiday:blizzard',
          group: holidayGroup,
          title: tr('Вызвать зимнюю метель (10 сек)', 'Trigger winter blizzard (10s)'),
          subtitle: tr('Усиленный снегопад на 10 секунд', 'Boosted snowfall for 10 seconds'),
          badge: tr('Эффект', 'Effect'),
          keywords: 'snow снег метель blizzard',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            triggerHolidayBlizzard(10000);
          },
        });
      }
      if (/fireworks|салют|фейерверк/i.test(q)) {
        filtered.push({
          id: 'holiday:fireworks',
          group: holidayGroup,
          title: tr('Запустить тахионный салют', 'Launch Tachyon fireworks'),
          subtitle: tr('Праздничный залп на экране', 'Holiday burst on screen'),
          badge: tr('Салют', 'Burst'),
          keywords: 'fireworks салют фейерверк',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            triggerHolidayFireworks(3500);
          },
        });
      }
      const matchEaster = /easter|пасхалк|секрет|secret/i.test(q);
      if (matchEaster) {
        filtered.push({
          id: 'holiday:launcher',
          group: holidayGroup,
          title: tr('Открыть панель секретных режимов', 'Open secret modes launcher'),
          subtitle: tr(
            'Быстрый запуск мини-игры, салюта, матрицы и курантов',
            'Quick launch for arcade, fireworks, matrix, and chime',
          ),
          badge: tr('Лаунчер', 'Launcher'),
          keywords: 'easter пасхалк секрет secret launcher',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayLauncher(true);
          },
        });
      }
      if (matchEaster || /arcade|game|игра|defender|аркада/i.test(q)) {
        filtered.push({
          id: 'holiday:arcade',
          group: holidayGroup,
          title: tr('Packet Defender (мини-игра)', 'Packet Defender (mini-game)'),
          subtitle: tr(
            'Лови полезные пакеты, уворачивайся от RST и DROP',
            'Catch good packets, dodge RST and DROP',
          ),
          badge: tr('Аркада', 'Arcade'),
          keywords: 'arcade game игра defender аркада easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('arcade');
          },
        });
      }
      if (matchEaster || /fireworks|салют|фейерверк/i.test(q)) {
        filtered.push({
          id: 'holiday:fireworks-interactive',
          group: holidayGroup,
          title: tr('Интерактивный салют по клику', 'Interactive click fireworks'),
          subtitle: tr(
            'Каждый клик по экрану запускает ракету с разрывом',
            'Every click launches a firework rocket',
          ),
          badge: tr('Салют', 'Fireworks'),
          keywords: 'fireworks салют фейерверк easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('fireworks_interactive');
          },
        });
      }
      if (matchEaster || /matrix|матрица|поток|дождь/i.test(q)) {
        filtered.push({
          id: 'holiday:matrix',
          group: holidayGroup,
          title: tr('Matrix-поток соединений', 'Matrix connection stream'),
          subtitle: tr(
            'Живые домены, секции и задержки роутера в стиле терминала',
            'Live router domains, sections, and latency rain',
          ),
          badge: tr('Терминал', 'Terminal'),
          keywords: 'matrix матрица поток дождь easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('matrix');
          },
        });
      }
      if (matchEaster || /поздравление|greeting|2027|новый год|newyear/i.test(q)) {
        filtered.push({
          id: 'holiday:greeting',
          group: holidayGroup,
          title: tr('Новогоднее поздравление 2027 и салют', 'New Year 2027 greeting & fireworks'),
          subtitle: tr(
            'Карточка с поздравлением и живым залпом салюта',
            'Greeting card with continuous fireworks show',
          ),
          badge: '2027',
          keywords: 'поздравление greeting 2027 новый год newyear easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('greeting');
          },
        });
      }
      if (matchEaster || /trace2027|2027|traceroute|трасс/i.test(q)) {
        filtered.push({
          id: 'holiday:trace2027',
          group: holidayGroup,
          title: tr('Трассировка traceroute 2027', 'Traceroute 2027'),
          subtitle: tr(
            'Пошаговая трассировка маршрута до 2027.01.01 00:00',
            'Step-by-step route trace to 2027.01.01 00:00',
          ),
          badge: tr('Сеть', 'Trace'),
          keywords: 'trace2027 2027 traceroute трасс easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('trace2027');
          },
        });
      }
      if (matchEaster || /countdown|куранты|отсчет|отсчёт|полночь|chime/i.test(q)) {
        filtered.push({
          id: 'holiday:countdown',
          group: holidayGroup,
          title: tr('Обратный отсчёт и куранты (10 сек)', 'Countdown and chime (10s)'),
          subtitle: tr(
            '10-секундный таймер с перезвоном и залпом салюта',
            '10-second timer with chimes and fireworks salvo',
          ),
          badge: tr('Таймер', 'Timer'),
          keywords: 'countdown куранты отсчет отсчёт полночь chime easter пасхалк секрет',
          run: () => {
            if (!isHolidayActive()) setHolidayMode('on');
            openHolidayFeature('countdown');
          },
        });
      }
      if (/newyear|holiday|новый год|праздник|frost/i.test(q)) {
        filtered.push({
          id: 'holiday:winter-frost',
          group: holidayGroup,
          title: tr(
            'Переключить праздничную атмосферу и тему Winter Frost',
            'Toggle holiday atmosphere & Winter Frost theme',
          ),
          subtitle: tr(
            'Активирует сезонную тему и праздничные эффекты',
            'Activates the seasonal theme and holiday effects',
          ),
          badge: tr('Сезонная', 'Seasonal'),
          keywords: 'newyear holiday новый год праздник frost',
          run: () => {
            void applyAndBroadcastTheme({ mode: 'manual', themeId: 'winter-frost' });
            setHolidayMode('on');
            triggerHolidayFireworks(3500);
          },
        });
      }
    }

    return filtered;
  }, [
    query,
    navItems,
    store,
    effectiveRuntime,
    activeTheme.id,
    ecoActive,
    uiMode,
    layoutWidth,
    onOpenWizard,
    onOpenHistory,
    onOpenThemes,
    onOpenThemeBuilder,
    onToggleEco,
    onSetUiMode,
    onSetLayoutWidth,
    onRestartService,
    onNavigate,
  ]);

  useEffect(() => {
    if (!open) return;
    executedActionRef.current = false;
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
      if (!executedActionRef.current) {
        prevFocusRef.current?.focus?.();
      }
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
        executedActionRef.current = true;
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
      onMouseDown={(ev) => {
        overlayDownRef.current = ev.target === ev.currentTarget;
      }}
      onClick={(ev) => {
        const fromOverlay = overlayDownRef.current;
        overlayDownRef.current = false;
        if (fromOverlay && ev.target === ev.currentTarget) onClose();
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
            role="combobox"
            aria-autocomplete="list"
            aria-expanded="true"
            aria-controls="tachyon-cmdk-list"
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

        <div id="tachyon-cmdk-list" class="tachyon-cmdk-list" role="listbox">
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
                      executedActionRef.current = true;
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
        <div class="tachyon-cmdk-ftr">
          <span>{tr('↑↓ — выбор · Enter — открыть · Esc — закрыть', '↑↓ navigate · Enter open · Esc close')}</span>
          <span>{tr('Палитра команд Tachyon', 'Tachyon Command Palette')}</span>
        </div>
      </div>
    </div>
  );
}
