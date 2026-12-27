import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { openModal } from '../store/modalStore';
import {
  BUILTIN_THEMES,
  FONT_MONO_PRESETS,
  FONT_SANS_PRESETS,
  FONT_SIZE_PRESETS,
  type FontMonoPresetId,
  type FontSansPresetId,
  type TachyonThemeDefinition,
  type ThemeAutoMode,
} from '../theme/catalog';
import {
  loadThemeConfig,
  saveThemeConfig,
  type ThemeConfig,
} from '../theme/engine';
import { Switch } from './Switch';

type ThemeListener = (theme: TachyonThemeDefinition) => void;
const themeListeners = new Set<ThemeListener>();

function getActiveThemeDef(cfg: ThemeConfig = loadThemeConfig()): TachyonThemeDefinition {
  const id =
    cfg.mode === 'system'
      ? typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function' &&
        window.matchMedia('(prefers-color-scheme: dark)').matches
        ? cfg.darkThemeId
        : cfg.lightThemeId
      : cfg.themeId;
  return BUILTIN_THEMES.find((t) => t.id === id) ?? BUILTIN_THEMES[0];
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

export function ThemeModalContent() {
  const [cfg, setCfg] = useState<ThemeConfig>(() => loadThemeConfig());

  const update = (patch: Partial<ThemeConfig>) => {
    const optimistic: ThemeConfig = { ...cfg, ...patch };
    setCfg(optimistic);
    void applyAndBroadcastTheme(patch).then((saved) => {
      setCfg(saved);
    });
  };

  const activeTheme = getActiveThemeDef(cfg);

  const autoModes: Array<{ id: ThemeAutoMode; ru: string; en: string }> = [
    { id: 'manual', ru: 'Вручную', en: 'Manual' },
    { id: 'system', ru: 'Как в браузере', en: 'Follow browser' },
    { id: 'schedule', ru: 'По расписанию', en: 'Schedule' },
  ];

  return (
    <div class="tachyon-theme-modal-body ty-stack">
      <div class="tachyon-theme-section">
        <div class="tachyon-theme-section__row">
          <div class="tachyon-theme-meta-lbl">
            {tr('Режим переключения', 'Theme mode')}
          </div>
          <div class="tachyon-theme-scheme-tabs">
            {autoModes.map((m) => (
              <button
                key={m.id}
                type="button"
                class={`tachyon-theme-scheme-btn${cfg.mode === m.id ? ' is-active' : ''}`}
                data-theme-mode-btn={m.id}
                onClick={() => update({ mode: m.id })}
              >
                {tr(m.ru, m.en)}
              </button>
            ))}
          </div>
        </div>

        {cfg.mode === 'schedule' && (
          <div class="ty-row ty-row--wrap" style={{ marginTop: '8px' }}>
            <label class="ty-row" style={{ fontSize: '12px', color: 'var(--text2)' }}>
              {tr('Ночь с', 'Night from')}
              <input
                type="time"
                class="ty-input"
                style={{ width: 'auto' }}
                value={cfg.scheduleStart}
                onInput={(ev) =>
                  update({
                    scheduleStart: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </label>
            <label class="ty-row" style={{ fontSize: '12px', color: 'var(--text2)' }}>
              {tr('до', 'to')}
              <input
                type="time"
                class="ty-input"
                style={{ width: 'auto' }}
                value={cfg.scheduleEnd}
                onInput={(ev) =>
                  update({
                    scheduleEnd: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </label>
          </div>
        )}

        <div class="tachyon-theme-section__row" style={{ marginTop: '10px' }}>
          <span class="tachyon-theme-meta-lbl">
            {tr('Фоновая анимация', 'Background animation')}
          </span>
          <Switch
            checked={cfg.bgAnimation}
            label={tr('Фоновая анимация', 'Background animation')}
            onChange={(checked) => update({ bgAnimation: checked })}
          />
        </div>
      </div>

      <div class="tachyon-theme-section">
        <div class="tachyon-theme-typo-grid">
          <div class="tachyon-auth-field">
            <label class="tachyon-theme-meta-lbl" for="ty-font-sans-select">
              {tr('Основной шрифт', 'Interface font')}
            </label>
            <select
              id="ty-font-sans-select"
              class="ty-input"
              value={cfg.fontSans}
              onChange={(ev) =>
                update({
                  fontSans: (ev.currentTarget as HTMLSelectElement)
                    .value as FontSansPresetId,
                })
              }
            >
              {FONT_SANS_PRESETS.map((p) => (
                <option key={p.id} value={p.id}>
                  {tr(p.labelRu, p.labelEn)}
                </option>
              ))}
            </select>
          </div>

          <div class="tachyon-auth-field">
            <label class="tachyon-theme-meta-lbl" for="ty-font-mono-select">
              {tr('Моноширинный шрифт', 'Monospace font')}
            </label>
            <select
              id="ty-font-mono-select"
              class="ty-input"
              value={cfg.fontMono}
              onChange={(ev) =>
                update({
                  fontMono: (ev.currentTarget as HTMLSelectElement)
                    .value as FontMonoPresetId,
                })
              }
            >
              {FONT_MONO_PRESETS.map((p) => (
                <option key={p.id} value={p.id}>
                  {tr(p.labelRu, p.labelEn)}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div class="tachyon-theme-section__row" style={{ marginTop: '10px' }}>
          <div class="tachyon-theme-meta-lbl">
            {tr('Размер текста', 'Font size')}
          </div>
          <div class="tachyon-theme-scheme-tabs">
            {FONT_SIZE_PRESETS.map((sz) => (
              <button
                key={sz.id}
                type="button"
                class={`tachyon-theme-scheme-btn${cfg.fontSize === sz.id ? ' is-active' : ''}`}
                data-font-size-btn={sz.id}
                onClick={() => update({ fontSize: sz.id })}
              >
                {tr(sz.labelRu, sz.labelEn)}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div class="tachyon-theme-cards-grid">
        {BUILTIN_THEMES.map((theme) => {
          const isCurrent = theme.id === activeTheme.id;
          const isAutoDay =
            cfg.mode !== 'manual' && theme.id === cfg.lightThemeId;
          const isAutoNight =
            cfg.mode !== 'manual' && theme.id === cfg.darkThemeId;
          const tags: string[] = [];
          if (isAutoDay) tags.push(tr('День', 'Day'));
          if (isAutoNight) tags.push(tr('Ночь', 'Night'));
          if (isCurrent) tags.push(tr('Активна', 'Active'));
          const statusText = tags.join(' · ');

          return (
            <button
              key={theme.id}
              type="button"
              class={`tachyon-theme-card${isCurrent ? ' is-active' : ''}`}
              data-theme-card-id={theme.id}
              aria-pressed={isCurrent}
              onClick={() => {
                if (cfg.mode === 'manual') {
                  update({ themeId: theme.id });
                } else if (theme.scheme === 'light') {
                  update({ lightThemeId: theme.id, themeId: theme.id });
                } else {
                  update({ darkThemeId: theme.id, themeId: theme.id });
                }
              }}
            >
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
                  <span
                    class="tachyon-theme-card__dot"
                    style={{ background: theme.colors.accent }}
                  />
                  <span
                    class="tachyon-theme-card__dot"
                    style={{ background: theme.colors.success }}
                  />
                  <span
                    class="tachyon-theme-card__dot"
                    style={{ background: theme.colors.warn }}
                  />
                  <span
                    class="tachyon-theme-card__dot"
                    style={{ background: theme.colors.danger }}
                  />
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
              <div class="tachyon-theme-card__footer">
                <div class="tachyon-theme-card__name-wrap">
                  <span class="tachyon-theme-card__name">{theme.name}</span>
                  <span class="tachyon-theme-card__scheme">
                    {theme.scheme === 'light'
                      ? tr('Светлая', 'Light')
                      : tr('Тёмная', 'Dark')}
                  </span>
                </div>
                {statusText && (
                  <span class="tachyon-theme-card__active-tag">
                    {statusText}
                  </span>
                )}
              </div>
            </button>
          );
        })}
      </div>
    </div>
  );
}

export function openThemeModal(): string {
  return openModal({
    id: 'tachyon-theme-modal',
    title: tr('Оформление и темы', 'Appearance & Themes'),
    size: 'lg',
    content: <ThemeModalContent />,
  });
}
