import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';
import {
  BUILTIN_THEMES,
  DEFAULT_DARK_THEME_ID,
  DEFAULT_LIGHT_THEME_ID,
  DEFAULT_THEME_ID,
  FONT_MONO_PRESETS,
  FONT_SANS_PRESETS,
  FONT_SIZE_PRESETS,
  deleteCustomTheme,
  loadCustomThemes,
  type FontMonoPresetId,
  type FontSansPresetId,
  type TachyonThemeDefinition,
  type ThemeAutoMode,
} from '../theme/catalog';
import { loadThemeConfig, type ThemeConfig } from '../theme/engine';
import {
  applyAndBroadcastTheme,
  getActiveThemeDef,
  openThemeBuilderLazy,
  subscribeActiveTheme,
} from '../theme/activeTheme';
import {
  setHolidayMode,
  useHolidayState,
  type HolidayMode,
} from '../theme/holiday';

export interface ThemePickerPanelProps {
  inline?: boolean;
}

export function ThemePickerPanel({ inline = false }: ThemePickerPanelProps) {
  const [cfg, setCfg] = useState<ThemeConfig>(() => loadThemeConfig());
  const [customThemes, setCustomThemes] = useState<TachyonThemeDefinition[]>(
    () => loadCustomThemes(),
  );
  const holiday = useHolidayState();

  const refreshCustom = () => setCustomThemes(loadCustomThemes());

  useEffect(() => {
    return subscribeActiveTheme(() => {
      setCfg(loadThemeConfig());
      setCustomThemes(loadCustomThemes());
    });
  }, []);

  const update = (patch: Partial<ThemeConfig>) => {
    setCfg((prev) => ({ ...prev, ...patch }));
    void applyAndBroadcastTheme(patch).then((saved) => {
      setCfg(saved);
    });
  };

  const activeTheme = getActiveThemeDef(cfg);
  const allThemes = [...BUILTIN_THEMES, ...customThemes];
  const lightThemes = allThemes.filter((t) => t.scheme === 'light');
  const darkThemes = allThemes.filter((t) => t.scheme === 'dark');

  const autoModes: Array<{ id: ThemeAutoMode; ru: string; en: string }> = [
    { id: 'manual', ru: 'Вручную', en: 'Manual' },
    { id: 'system', ru: 'Как в браузере', en: 'Browser' },
    { id: 'schedule', ru: 'По расписанию', en: 'Schedule' },
  ];

  const subText =
    cfg.mode === 'system'
      ? `${tr('Режим: как в браузере', 'Mode: follow browser')} · ${tr('Активная тема:', 'Active theme:')} ${activeTheme.name}`
      : cfg.mode === 'schedule'
        ? `${tr('Режим: по расписанию', 'Mode: schedule')} (${cfg.scheduleStart}–${cfg.scheduleEnd}) · ${tr('Активная тема:', 'Active theme:')} ${activeTheme.name}`
        : `${tr('Активная тема:', 'Active theme:')} ${activeTheme.name}`;

  const selectThemeCard = (theme: TachyonThemeDefinition) => {
    if (cfg.mode === 'manual') {
      update({ themeId: theme.id });
    } else if (theme.scheme === 'light') {
      update({ lightThemeId: theme.id });
    } else {
      update({ darkThemeId: theme.id });
    }
  };

  const renderPreview = (theme: TachyonThemeDefinition) => (
    <div
      class="tachyon-theme-card__preview"
      style={{
        background: theme.colors.bg,
        borderColor: theme.colors.elevated,
      }}
    >
      <div
        class="tachyon-theme-card__preview-bar"
        style={{ background: theme.colors.surface }}
      >
        <span class="tachyon-theme-card__dot" style={{ background: theme.colors.accent }} />
        <span class="tachyon-theme-card__dot" style={{ background: theme.colors.success }} />
        <span class="tachyon-theme-card__dot" style={{ background: theme.colors.warn }} />
        <span class="tachyon-theme-card__dot" style={{ background: theme.colors.danger }} />
      </div>
      <div class="tachyon-theme-card__preview-lines">
        <span
          class="tachyon-theme-card__line"
          style={{ background: theme.colors.text, width: '65%' }}
        />
        <span
          class="tachyon-theme-card__line"
          style={{ background: theme.colors.text2, width: '42%' }}
        />
      </div>
    </div>
  );

  const renderThemeSelect = (
    id: string,
    label: string,
    attr: 'day' | 'night',
    list: TachyonThemeDefinition[],
    value: string,
    onSelect: (v: string) => void,
  ) => (
    <div class="tachyon-theme-meta-col">
      <label class="tachyon-theme-meta-lbl" for={id}>{label}</label>
      <select
        id={id}
        class="ty-select"
        data-theme-day-select={attr === 'day' ? '' : undefined}
        data-theme-night-select={attr === 'night' ? '' : undefined}
        value={value}
        onChange={(ev) => onSelect((ev.currentTarget as HTMLSelectElement).value)}
      >
        {(list.length ? list : allThemes).map((t) => (
          <option key={t.id} value={t.id}>
            {`${t.name} (${t.scheme === 'light' ? tr('Светлая', 'Light') : tr('Тёмная', 'Dark')})`}
          </option>
        ))}
      </select>
    </div>
  );

  const renderFontSelect = <T extends string>(
    id: string,
    label: string,
    presets: ReadonlyArray<{ id: T; labelRu: string; labelEn: string }>,
    value: T,
    onSelect: (v: T) => void,
  ) => (
    <div class="tachyon-theme-meta-col">
      <label class="tachyon-theme-meta-lbl" for={id}>{label}</label>
      <select
        id={id}
        class="ty-select"
        value={value}
        onChange={(ev) => onSelect((ev.currentTarget as HTMLSelectElement).value as T)}
      >
        {presets.map((p) => (
          <option key={p.id} value={p.id}>{tr(p.labelRu, p.labelEn)}</option>
        ))}
      </select>
    </div>
  );

  const rootClass = inline ? 'tachyon-theme-settings-card' : 'tachyon-theme-modal-body';

  return (
    <div
      class={rootClass}
      data-theme-settings-card={inline ? '' : undefined}
    >
      <div class="tachyon-theme-settings-hdr">
        <div>
          <div class="tachyon-theme-settings-title">
            {tr('Цветовая тема интерфейса', 'Interface Color Theme')}
          </div>
          <div class="tachyon-theme-settings-sub">{subText}</div>
        </div>
        <div class="tachyon-theme-settings-actions">
          <button
            type="button"
            class={`btn btn-sm tachyon-theme-anim-btn${cfg.bgAnimation ? ' is-active' : ''}`}
            aria-pressed={cfg.bgAnimation}
            data-theme-anim-btn
            onClick={() => update({ bgAnimation: !cfg.bgAnimation })}
          >
            {cfg.bgAnimation
              ? tr('Анимация фона: Вкл', 'Background animation: On')
              : tr('Анимация фона: Выкл', 'Background animation: Off')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            data-open-theme-json
            onClick={() =>
              openThemeBuilderLazy({ openJsonInitially: true, onChanged: refreshCustom })
            }
          >
            {tr('Импорт JSON', 'Import JSON')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-primary"
            data-open-theme-builder
            onClick={() => openThemeBuilderLazy({ onChanged: refreshCustom })}
          >
            {tr('+ Своя тема', '+ Custom Theme')}
          </button>
        </div>
      </div>

      <div class="tachyon-theme-auto-bar">
        <div class="tachyon-theme-auto-modes">
          <div class="tachyon-theme-meta-lbl">
            {tr('Режим переключения', 'Switching mode')}
          </div>
          <div class="tachyon-theme-scheme-tabs">
            {autoModes.map((m) => (
              <button
                key={m.id}
                type="button"
                class={`tachyon-theme-scheme-btn${cfg.mode === m.id ? ' is-active' : ''}`}
                aria-pressed={cfg.mode === m.id}
                data-theme-mode-btn={m.id}
                onClick={() => update({ mode: m.id })}
              >
                {tr(m.ru, m.en)}
              </button>
            ))}
          </div>
        </div>

        {(cfg.mode === 'system' || cfg.mode === 'schedule') && (
          <div class="tachyon-theme-auto-pair">
            {renderThemeSelect(
              'tachyon-theme-day-select',
              tr('Светлая (дневная) тема', 'Light (day) theme'),
              'day',
              lightThemes,
              cfg.lightThemeId,
              (lightThemeId) => update({ lightThemeId }),
            )}
            {renderThemeSelect(
              'tachyon-theme-night-select',
              tr('Тёмная (ночная) тема', 'Dark (night) theme'),
              'night',
              darkThemes,
              cfg.darkThemeId,
              (darkThemeId) => update({ darkThemeId }),
            )}
          </div>
        )}

        {cfg.mode === 'schedule' && (
          <div class="tachyon-theme-auto-schedule">
            {(
              [
                ['tachyon-theme-schedule-start', tr('Начало ночной темы', 'Night theme start'), cfg.scheduleStart, 'scheduleStart'],
                ['tachyon-theme-schedule-end', tr('Начало дневной темы', 'Day theme start'), cfg.scheduleEnd, 'scheduleEnd'],
              ] as const
            ).map(([id, label, value, key]) => (
              <div key={id} class="tachyon-theme-meta-col">
                <label class="tachyon-theme-meta-lbl" for={id}>{label}</label>
                <input
                  id={id}
                  type="time"
                  class="ty-input tachyon-theme-time-input"
                  value={value}
                  onInput={(ev) =>
                    update({ [key]: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
            ))}
          </div>
        )}
      </div>

      <div class="tachyon-theme-auto-bar">
        <div class="tachyon-theme-auto-pair">
          {renderFontSelect<FontSansPresetId>(
            'tachyon-font-sans-select',
            tr('Шрифт интерфейса', 'Interface font'),
            FONT_SANS_PRESETS,
            cfg.fontSans,
            (fontSans) => update({ fontSans }),
          )}
          {renderFontSelect<FontMonoPresetId>(
            'tachyon-font-mono-select',
            tr('Моноширинный шрифт', 'Monospace font'),
            FONT_MONO_PRESETS,
            cfg.fontMono,
            (fontMono) => update({ fontMono }),
          )}
        </div>

        <div class="tachyon-theme-auto-modes">
          <div class="tachyon-theme-meta-lbl">
            {tr('Размер текста', 'Font size')}
          </div>
          <div class="tachyon-theme-scheme-tabs">
            {FONT_SIZE_PRESETS.map((sz) => (
              <button
                key={sz.id}
                type="button"
                class={`tachyon-theme-scheme-btn${cfg.fontSize === sz.id ? ' is-active' : ''}`}
                aria-pressed={cfg.fontSize === sz.id}
                data-font-size-btn={sz.id}
                onClick={() => update({ fontSize: sz.id })}
              >
                {tr(sz.labelRu, sz.labelEn)}
              </button>
            ))}
          </div>
        </div>

        <div class="tachyon-theme-auto-modes">
          <div class="tachyon-theme-meta-lbl">
            {tr('Праздничная атмосфера', 'Holiday atmosphere')}
          </div>
          <div class="tachyon-theme-scheme-tabs">
            {(
              [
                ['auto', 'Авто', 'Auto'],
                ['on', 'Вкл', 'On'],
                ['off', 'Выкл', 'Off'],
              ] as const
            ).map(([id, ru, en]) => (
              <button
                key={id}
                type="button"
                class={`tachyon-theme-scheme-btn${holiday.mode === id ? ' is-active' : ''}`}
                aria-pressed={holiday.mode === id}
                data-holiday-mode-btn={id}
                onClick={() => setHolidayMode(id as HolidayMode)}
              >
                {tr(ru, en)}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div class="tachyon-theme-cards-grid">
        {allThemes.map((theme) => {
          const isCurrent = theme.id === activeTheme.id;
          const isCustom = !theme.builtin;
          const tags: string[] = [];
          if (cfg.mode !== 'manual' && theme.id === cfg.lightThemeId) tags.push(tr('День', 'Day'));
          if (cfg.mode !== 'manual' && theme.id === cfg.darkThemeId) tags.push(tr('Ночь', 'Night'));
          if (isCurrent) tags.push(tr('Активна', 'Active'));
          const statusText = tags.join(' · ');
          const displayName =
            theme.id === 'winter-frost'
              ? tr('Зимняя ночь', 'Winter Frost')
              : theme.name;
          const footer = (
            <div class="tachyon-theme-card__footer">
              <div class="tachyon-theme-card__name-wrap">
                <span class="tachyon-theme-card__name">
                  {displayName}
                  {theme.seasonal && (
                    <span class="tachyon-theme-card__seasonal-badge">
                      {tr('Сезонная', 'Seasonal')}
                    </span>
                  )}
                </span>
                <span class="tachyon-theme-card__scheme">
                  {theme.scheme === 'light' ? tr('Светлая', 'Light') : tr('Тёмная', 'Dark')}
                </span>
              </div>
              {isCustom ? (
                <div class="tachyon-theme-card__custom-ops">
                  <button
                    type="button"
                    class="btn tachyon-theme-mini-btn"
                    aria-label={tr('Редактировать тему', 'Edit theme')}
                    title={tr('Редактировать тему', 'Edit theme')}
                    onClick={() =>
                      openThemeBuilderLazy({ editingTheme: theme, onChanged: refreshCustom })
                    }
                  >
                    {tr('Изм.', 'Edit')}
                  </button>
                  <button
                    type="button"
                    class="btn tachyon-theme-mini-btn"
                    aria-label={tr('Удалить тему', 'Delete theme')}
                    title={tr('Удалить тему', 'Delete theme')}
                    onClick={() => {
                      deleteCustomTheme(theme.id);
                      refreshCustom();
                      const patch: Partial<ThemeConfig> = {};
                      if (cfg.themeId === theme.id) patch.themeId = DEFAULT_THEME_ID;
                      if (cfg.lightThemeId === theme.id) patch.lightThemeId = DEFAULT_LIGHT_THEME_ID;
                      if (cfg.darkThemeId === theme.id) patch.darkThemeId = DEFAULT_DARK_THEME_ID;
                      if (Object.keys(patch).length > 0) update(patch);
                    }}
                  >
                    ×
                  </button>
                </div>
              ) : (
                statusText && <span class="tachyon-theme-card__active-tag">{statusText}</span>
              )}
            </div>
          );

          return isCustom ? (
            <div
              key={theme.id}
              class={`tachyon-theme-card${isCurrent ? ' is-active' : ''}`}
              data-custom-theme-card-id={theme.id}
            >
              <button
                type="button"
                class="tachyon-theme-custom-preview-btn"
                aria-pressed={isCurrent}
                onClick={() => selectThemeCard(theme)}
              >
                {renderPreview(theme)}
              </button>
              {footer}
            </div>
          ) : (
            <button
              key={theme.id}
              type="button"
              class={`tachyon-theme-card${isCurrent ? ' is-active' : ''}`}
              data-theme-card-id={theme.id}
              aria-pressed={isCurrent}
              onClick={() => selectThemeCard(theme)}
            >
              {renderPreview(theme)}
              {footer}
            </button>
          );
        })}
      </div>
    </div>
  );
}
