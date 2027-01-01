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
    const addQ = (id: string, title: string, subtitle: string, badge: string, keywords: string, run: () => void) =>
      out.push({ id, group: quickGroup, title, subtitle, badge, keywords, run });

    if (onOpenWizard) {
      addQ(
        'act:wizard',
        tr('Мастер настройки подключения', 'Connection Setup Wizard'),
        tr(
          'Добавить подписку, прокси-ссылку, туннель или сервер по шагам',
          'Add subscription, proxy link, tunnel or server step by step',
        ),
        tr('Мастер', 'Wizard'),
        'wizard setup connection vless awg подключение',
        onOpenWizard,
      );
    }

    if (onOpenHistory) {
      addQ(
        'act:history',
        tr('История конфигураций и откат', 'Configuration History & Rollback'),
        tr(
          'Просмотр несохранённых изменений и точек восстановления',
          'Review unsaved changes and restore points',
        ),
        tr('История', 'History'),
        'history rollback lkg snapshot история откат',
        onOpenHistory,
      );
    }

    const nextMode: UiMode = uiMode === 'simple' ? 'advanced' : 'simple';
    addQ(
      'act:ui-mode',
      nextMode === 'advanced'
        ? tr('Включить расширенный режим', 'Switch to Advanced Mode')
        : tr('Включить обычный режим', 'Switch to Simple Mode'),
      tr(
        'Переключение детализации параметров в формах и настройках',
        'Toggle detailed form parameters',
      ),
      nextMode === 'advanced'
        ? tr('Расшир.', 'Advanced')
        : tr('Обычный', 'Simple'),
      'mode simple advanced режим',
      () => onSetUiMode(nextMode),
    );

    const nextWidth = layoutWidth === 'compact' ? 'full' : 'compact';
    addQ(
      'act:layout-width',
      nextWidth === 'compact'
        ? tr('Включить компактную ширину (1360px)', 'Use Compact Layout (1360px)')
        : tr('Растянуть интерфейс на всю ширину', 'Use Full Width Layout'),
      tr(
        'Центрированный компактный макет или полноэкранная ширина',
        'Centered compact container or full-bleed viewport width',
      ),
      nextWidth === 'compact' ? '1360px' : '100%',
      'width compact full layout ширина',
      () => onSetLayoutWidth(nextWidth),
    );

    if (onOpenThemes) {
      addQ(
        'act:themes',
        tr('Оформление, шрифты и темы', 'Appearance, Fonts & Themes'),
        tr(
          'Выбор из 19 цветовых тем, шрифтов и размера интерфейса',
          'Choose among 19 color themes, fonts and interface scale',
        ),
        tr('Тема', 'Theme'),
        'theme palette color font тема цвет шрифт',
        onOpenThemes,
      );
    }

    if (onOpenThemeBuilder) {
      addQ(
        'act:theme-builder',
        tr('Создать свою тему / Импорт JSON', 'Create Custom Theme / Import JSON'),
        tr(
          '12 цветовых токенов, живой предпросмотр и импорт JSON/JSONC',
          '12 color tokens, live preview and JSON/JSONC import',
        ),
        tr('Палитра', 'Builder'),
        'custom theme builder json import конструктор тема палитра',
        onOpenThemeBuilder,
      );
    }

    if (onToggleEco) {
      addQ(
        'act:eco-mode',
        ecoActive
          ? tr('Выключить эко-режим (Lite)', 'Disable Eco Mode (Lite)')
          : tr('Включить эко-режим (Lite)', 'Enable Eco Mode (Lite)'),
        tr(
          'Экономия RAM/CPU на роутере за счёт снижения фоновых проверок',
          'Reduce router RAM/CPU usage by lowering background checks',
        ),
        ecoActive ? tr('Вкл', 'On') : tr('Выкл', 'Off'),
        'eco lite mode эко экономия ram cpu',
        onToggleEco,
      );
    }

    if (navItems.some((n) => n.key === 'settings:navigation')) {
      addQ(
        'act:panel-auth',
        tr('Авторизация и пароль панели', 'Panel Login & Password'),
        tr(
          'Переключение режима входа (LuCI / свой пароль) и смена пароля',
          'Switch login mode (LuCI / custom password) and change credentials',
        ),
        tr('Вход', 'Auth'),
        'auth login password вход пароль авторизация',
        () => onNavigate('settings:navigation'),
      );
    }

    if (onRestartService) {
      addQ(
        'act:restart',
        tr('Перезапустить службу Tachyon', 'Restart Tachyon Service'),
        tr(
          'Перезапуск основного сервиса маршрутизации',
          'Restart the core routing service',
        ),
        tr('Служба', 'Service'),
        'restart reload перезапуск',
        onRestartService,
      );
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
      const addH = (id: string, title: string, subtitle: string, badge: string, keywords: string, fn: () => void) =>
        filtered.push({
          id: `holiday:${id}`,
          group: holidayGroup,
          title,
          subtitle,
          badge,
          keywords,
          run: () => { if (!isHolidayActive()) setHolidayMode('on'); fn(); },
        });
      const matchEaster = /easter|пасхалк|секрет|secret/i.test(q);
      const matchFw = /fireworks|салют|фейерверк/i.test(q);
      if (/snow|снег|метель|blizzard/i.test(q)) {
        addH('blizzard', tr('Вызвать зимнюю метель (10 сек)', 'Trigger winter blizzard (10s)'), tr('Усиленный снегопад на 10 секунд', 'Boosted snowfall for 10 seconds'), tr('Эффект', 'Effect'), 'snow снег метель blizzard', () => triggerHolidayBlizzard(10000));
      }
      if (matchFw) {
        addH('fireworks', tr('Запустить тахионный салют', 'Launch Tachyon fireworks'), tr('Праздничный залп на экране', 'Holiday burst on screen'), tr('Салют', 'Burst'), 'fireworks салют фейерверк', () => triggerHolidayFireworks(3500));
      }
      if (matchEaster) {
        addH('launcher', tr('Открыть панель секретных режимов', 'Open secret modes launcher'), tr('Быстрый запуск мини-игры, салюта, матрицы и курантов', 'Quick launch for arcade, fireworks, matrix, and chime'), tr('Лаунчер', 'Launcher'), 'easter пасхалк секрет secret launcher', () => openHolidayLauncher(true));
      }
      if (matchEaster || /arcade|game|игра|defender|аркада/i.test(q)) {
        addH('arcade', tr('Packet Defender (мини-игра)', 'Packet Defender (mini-game)'), tr('Лови полезные пакеты, уворачивайся от RST и DROP', 'Catch good packets, dodge RST and DROP'), tr('Аркада', 'Arcade'), 'arcade game игра defender аркада easter пасхалк секрет', () => openHolidayFeature('arcade'));
      }
      if (matchEaster || matchFw) {
        addH('fireworks-interactive', tr('Интерактивный салют по клику', 'Interactive click fireworks'), tr('Каждый клик по экрану запускает ракету с разрывом', 'Every click launches a firework rocket'), tr('Салют', 'Fireworks'), 'fireworks салют фейерверк easter пасхалк секрет', () => openHolidayFeature('fireworks_interactive'));
      }
      if (matchEaster || /matrix|матрица|поток|дождь/i.test(q)) {
        addH('matrix', tr('Matrix-поток соединений', 'Matrix connection stream'), tr('Живые домены, секции и задержки роутера в стиле терминала', 'Live router domains, sections, and latency rain'), tr('Терминал', 'Terminal'), 'matrix матрица поток дождь easter пасхалк секрет', () => openHolidayFeature('matrix'));
      }
      if (matchEaster || /поздравление|greeting|2027|новый год|newyear/i.test(q)) {
        addH('greeting', tr('Новогоднее поздравление 2027 и салют', 'New Year 2027 greeting & fireworks'), tr('Карточка с поздравлением и живым залпом салюта', 'Greeting card with continuous fireworks show'), '2027', 'поздравление greeting 2027 новый год newyear easter пасхалк секрет', () => openHolidayFeature('greeting'));
      }
      if (matchEaster || /trace2027|2027|traceroute|трасс/i.test(q)) {
        addH('trace2027', tr('Трассировка traceroute 2027', 'Traceroute 2027'), tr('Пошаговая трассировка маршрута до 2027.01.01 00:00', 'Step-by-step route trace to 2027.01.01 00:00'), tr('Сеть', 'Trace'), 'trace2027 2027 traceroute трасс easter пасхалк секрет', () => openHolidayFeature('trace2027'));
      }
      if (matchEaster || /countdown|куранты|отсчет|отсчёт|полночь|chime/i.test(q)) {
        addH('countdown', tr('Обратный отсчёт и куранты (10 сек)', 'Countdown and chime (10s)'), tr('10-секундный таймер с перезвоном и залпом салюта', '10-second timer with chimes and fireworks salvo'), tr('Таймер', 'Timer'), 'countdown куранты отсчет отсчёт полночь chime easter пасхалк секрет', () => openHolidayFeature('countdown'));
      }
      if (/newyear|holiday|новый год|праздник|frost/i.test(q)) {
        addH('winter-frost', tr('Переключить праздничную атмосферу и тему Winter Frost', 'Toggle holiday atmosphere & Winter Frost theme'), tr('Активирует сезонную тему и праздничные эффекты', 'Activates the seasonal theme and holiday effects'), tr('Сезонная', 'Seasonal'), 'newyear holiday новый год праздник frost', () => {
          void applyAndBroadcastTheme({ mode: 'manual', themeId: 'winter-frost' });
          setHolidayMode('on');
          triggerHolidayFireworks(3500);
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
