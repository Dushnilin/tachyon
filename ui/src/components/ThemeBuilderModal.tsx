import { useEffect, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { closeModal, openModal } from '../store/modalStore';
import { showToast } from '../store/toastStore';
import {
  BUILTIN_THEMES,
  CUSTOM_THEME_COLOR_FIELDS,
  computeThemeCssVars,
  deleteCustomTheme,
  inferSchemeFromBg,
  normalizeHexColor,
  normalizeThemeColors,
  parseThemeImportText,
  upsertCustomTheme,
  type TachyonThemeColors,
  type TachyonThemeDefinition,
  type ThemeScheme,
} from '../theme/catalog';
import { parseYamlOrJsonObject, toYaml } from '../helpers/yamlSerialize';
import { applyThemeConfig, resolveActiveTheme } from '../theme/engine';
import { ModalActions } from './Modal';
import { applyAndBroadcastTheme } from '../theme/activeTheme';
import { downloadBlobFile } from '../features/analytics/helpers';

function exportThemeYaml(theme: TachyonThemeDefinition): string {
  return toYaml({
    name: theme.name,
    scheme: theme.scheme,
    colors: normalizeThemeColors(theme.colors),
  });
}

export interface ThemeBuilderProps {
  editingTheme?: TachyonThemeDefinition | null;
  openJsonInitially?: boolean;
  onSaved?: (theme: TachyonThemeDefinition) => void;
  onDeleted?: (id: string) => void;
  onClose?: () => void;
}

export function ThemeBuilderModalContent({
  editingTheme,
  openJsonInitially = false,
  onSaved,
  onDeleted,
  onClose,
}: ThemeBuilderProps) {
  const base = editingTheme ?? resolveActiveTheme();
  const [name, setName] = useState(editingTheme?.name ?? tr('Моя тема', 'My Theme'));
  const [scheme, setScheme] = useState<ThemeScheme>(base.scheme);
  const [colors, setColors] = useState<TachyonThemeColors>({ ...base.colors });
  const [showJson, setShowJson] = useState(openJsonInitially);
  const [jsonText, setJsonText] = useState(() => exportThemeYaml(base));
  const [jsonError, setJsonError] = useState('');
  const [jsonOk, setJsonOk] = useState('');
  const [hexDrafts, setHexDrafts] = useState<Partial<Record<keyof TachyonThemeColors, string>>>({});
  const fileRef = useRef<HTMLInputElement>(null);
  const committedRef = useRef(false);

  useEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    const vars = computeThemeCssVars({ id: editingTheme?.id ?? 'preview', name, scheme, colors });
    for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
    root.setAttribute('data-tachyon-theme-scheme', scheme);
    root.setAttribute('data-darkmode', scheme === 'light' ? 'false' : 'true');
  }, [colors, scheme, name, editingTheme?.id]);

  useEffect(() => {
    return () => {
      if (!committedRef.current) applyThemeConfig();
    };
  }, []);

  const setToken = (key: keyof TachyonThemeColors, raw: string) => {
    const nextHex = normalizeHexColor(raw, colors[key]);
    setColors((prev) => {
      const next = { ...prev, [key]: nextHex };
      if (key === 'bg') {
        setScheme(inferSchemeFromBg(nextHex));
      }
      return next;
    });
  };

  const applyJsonImport = (raw: string, sourceLabel?: string) => {
    try {
      const trimmed = String(raw ?? '').trim();
      const asJson =
        trimmed.startsWith('{') || trimmed.startsWith('/*') || trimmed.startsWith('//')
          ? trimmed
          : JSON.stringify(parseYamlOrJsonObject(trimmed));
      const parsed = parseThemeImportText(asJson);
      setColors(parsed.colors);
      setHexDrafts({});
      if (parsed.scheme) setScheme(parsed.scheme);
      if (parsed.name) setName(parsed.name);
      setJsonError('');
      setJsonOk(
        sourceLabel
          ? tr(`Импортировано из ${sourceLabel}`, `Imported from ${sourceLabel}`)
          : tr('YAML успешно применён', 'YAML imported successfully'),
      );
    } catch {
      setJsonOk('');
      setJsonError(
        tr('Некорректный YAML/JSON темы', 'Invalid theme YAML/JSON'),
      );
    }
  };

  const handleCopyJson = async () => {
    const text = exportThemeYaml({
      id: editingTheme?.id ?? 'custom',
      name: name.trim() || 'Custom Theme',
      scheme,
      colors,
    });
    setJsonText(text);
    try {
      await navigator.clipboard?.writeText(text);
      showToast(tr('YAML темы скопирован', 'Theme YAML copied'), 'success');
    } catch {
      setShowJson(true);
      showToast(tr('Скопируйте YAML из поля ниже', 'Copy YAML from the field below'), 'info');
    }
  };

  const handleDownloadJson = () => {
    const text = exportThemeYaml({
      id: editingTheme?.id ?? 'custom',
      name: name.trim() || 'Custom Theme',
      scheme,
      colors,
    });
    downloadBlobFile(
      text,
      `${(name.trim() || 'custom-theme').toLowerCase().replace(/[^a-z0-9_-]+/g, '-')}.yaml`,
      'text/yaml;charset=utf-8',
    );
  };

  const handleSave = () => {
    committedRef.current = true;
    const saved = upsertCustomTheme({
      id: editingTheme?.id,
      name: name.trim() || tr('Моя тема', 'My Theme'),
      scheme,
      colors,
    });
    void applyAndBroadcastTheme({ mode: 'manual', themeId: saved.id });
    showToast(tr('Пользовательская тема сохранена', 'Custom theme saved'), 'success');
    onSaved?.(saved);
    onClose?.();
  };

  const handleDelete = () => {
    if (!editingTheme) return;
    committedRef.current = true;
    deleteCustomTheme(editingTheme.id);
    void applyAndBroadcastTheme({ mode: 'manual', themeId: BUILTIN_THEMES[0].id });
    showToast(tr('Тема удалена', 'Custom theme deleted'), 'success');
    onDeleted?.(editingTheme.id);
    onClose?.();
  };

  return (
    <div class="ty-stack tachyon-theme-builder" data-theme-builder>
      <div class="ty-row" style={{ gap: '10px', flexWrap: 'wrap', alignItems: 'flex-end' }}>
        <label class="tachyon-auth-field" style={{ flex: '1 1 200px' }}>
          <span class="tachyon-theme-meta-lbl">{tr('Название темы', 'Theme name')}</span>
          <input
            type="text"
            class="ty-input"
            data-theme-builder-name
            value={name}
            onInput={(ev) => setName((ev.currentTarget as HTMLInputElement).value)}
          />
        </label>
        <div class="tachyon-auth-field">
          <span class="tachyon-theme-meta-lbl">{tr('Схема', 'Scheme')}</span>
          <div class="tachyon-theme-scheme-tabs">
            {(['dark', 'light'] as ThemeScheme[]).map((s) => (
              <button
                key={s}
                type="button"
                class={`tachyon-theme-scheme-btn${scheme === s ? ' is-active' : ''}`}
                onClick={() => setScheme(s)}
              >
                {s === 'light' ? tr('Светлая', 'Light') : tr('Тёмная', 'Dark')}
              </button>
            ))}
          </div>
        </div>
        <div class="tachyon-auth-field">
          <span class="tachyon-theme-meta-lbl">{tr('База', 'Preset base')}</span>
          <select
            class="ty-select"
            style={{ width: 'auto' }}
            onChange={(ev) => {
              const found = BUILTIN_THEMES.find(
                (t) => t.id === (ev.currentTarget as HTMLSelectElement).value,
              );
              if (found) {
                setColors({ ...found.colors });
                setHexDrafts({});
                setScheme(found.scheme);
              }
            }}
          >
            <option value="">{tr('Копировать из…', 'Copy from…')}</option>
            {BUILTIN_THEMES.map((t) => (
              <option key={t.id} value={t.id}>
                {t.name}
              </option>
            ))}
          </select>
        </div>
      </div>

      <div
        class="tachyon-theme-builder__preview"
        style={{
          background: colors.bg,
          border: `1px solid ${colors.elevated}`,
          borderRadius: '10px',
          padding: '12px',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: '10px',
          flexWrap: 'wrap',
        }}
      >
        <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
          <strong style={{ color: colors.text, fontSize: '13.5px' }}>
            {name.trim() || tr('Предпросмотр', 'Preview')}
          </strong>
          <span style={{ color: colors.text2, fontSize: '12px' }}>
            {tr('Предпросмотр поверхности, текста и акцентов', 'Surface, text and accent preview')}
          </span>
        </div>
        <div class="ty-row" style={{ gap: '6px' }}>
          <span style={{ padding: '4px 10px', borderRadius: '6px', background: colors.accent, color: '#fff', fontSize: '11.5px', fontWeight: 600 }}>
            {tr('Акцент', 'Accent')}
          </span>
          <span style={{ padding: '4px 8px', borderRadius: '6px', background: colors.surface, color: colors.success, border: `1px solid ${colors.elevated}`, fontSize: '11px' }}>
            OK
          </span>
          <span style={{ padding: '4px 8px', borderRadius: '6px', background: colors.surface, color: colors.warn, border: `1px solid ${colors.elevated}`, fontSize: '11px' }}>
            WARN
          </span>
          <span style={{ padding: '4px 8px', borderRadius: '6px', background: colors.surface, color: colors.danger, border: `1px solid ${colors.elevated}`, fontSize: '11px' }}>
            ERR
          </span>
        </div>
      </div>

      <div class="tachyon-theme-builder__grid">
        {CUSTOM_THEME_COLOR_FIELDS.map((field) => (
          <label
            key={field.key}
            class="tachyon-theme-builder__token"
            data-theme-color-token={field.key}
          >
            <span class="tachyon-theme-meta-lbl">{tr(field.labelRu, field.labelEn)}</span>
            <div class="ty-row" style={{ gap: '6px' }}>
              <input
                type="color"
                class="tachyon-theme-builder__swatch"
                value={colors[field.key]}
                aria-label={tr(field.labelRu, field.labelEn)}
                onInput={(ev) => {
                  const val = (ev.currentTarget as HTMLInputElement).value;
                  setHexDrafts((prev) => {
                    if (!(field.key in prev)) return prev;
                    const next = { ...prev };
                    delete next[field.key];
                    return next;
                  });
                  setToken(field.key, val);
                }}
              />
              <input
                type="text"
                class="ty-input mono"
                style={{ fontSize: '12px', minWidth: 0 }}
                value={hexDrafts[field.key] ?? colors[field.key]}
                onInput={(ev) => {
                  const raw = (ev.currentTarget as HTMLInputElement).value;
                  setHexDrafts((prev) => ({ ...prev, [field.key]: raw }));
                  const norm = normalizeHexColor(raw, '');
                  if (norm) setToken(field.key, norm);
                }}
                onBlur={() =>
                  setHexDrafts((prev) => {
                    if (!(field.key in prev)) return prev;
                    const next = { ...prev };
                    delete next[field.key];
                    return next;
                  })
                }
              />
            </div>
          </label>
        ))}
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class="btn btn-sm"
          onClick={() => {
            if (!showJson) {
              setJsonText(
                exportThemeYaml({
                  id: editingTheme?.id ?? 'custom',
                  name: name.trim() || 'Custom Theme',
                  scheme,
                  colors,
                }),
              );
            }
            setShowJson((v) => !v);
          }}
        >
          {showJson
            ? tr('Скрыть YAML', 'Hide YAML')
            : tr('Импорт / экспорт YAML', 'Import / Export YAML')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => void handleCopyJson()}>
          {tr('Копировать YAML', 'Copy YAML')}
        </button>
        <button type="button" class="btn btn-sm" onClick={handleDownloadJson}>
          {tr('Скачать .yaml', 'Download .yaml')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          onClick={() => fileRef.current?.click()}
        >
          {tr('Загрузить .yaml', 'Load .yaml')}
        </button>
        <input
          ref={fileRef}
          type="file"
          accept=".yaml,.yml,.json,.jsonc,text/yaml,application/json"
          style={{ display: 'none' }}
          onChange={(ev) => {
            const file = (ev.currentTarget as HTMLInputElement).files?.[0];
            if (!file) return;
            void file.text().then((text) => {
              setJsonText(text);
              setShowJson(true);
              applyJsonImport(text, file.name);
            });
          }}
        />
      </div>

      {showJson && (
        <div class="ty-stack" style={{ gap: '6px' }} data-theme-json-panel>
          <textarea
            class="ty-textarea mono"
            rows={7}
            style={{ fontSize: '12px' }}
            value={jsonText}
            placeholder={tr(
              'Вставьте JSON / JSONC темы (поддерживаются colors, // комментарии и #hex)…',
              'Paste theme JSON / JSONC (supports colors, // comments and #hex)…',
            )}
            onInput={(ev) =>
              setJsonText((ev.currentTarget as HTMLTextAreaElement).value)
            }
          />
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              data-theme-apply-json
              onClick={() => applyJsonImport(jsonText)}
            >
              {tr('Применить JSON', 'Apply JSON')}
            </button>
            {jsonError && (
              <span style={{ color: 'var(--danger)', fontSize: '12px' }}>
                {jsonError}
              </span>
            )}
            {jsonOk && (
              <span style={{ color: 'var(--success)', fontSize: '12px' }}>
                {jsonOk}
              </span>
            )}
          </div>
        </div>
      )}

      <ModalActions>
        {editingTheme && (
          <button
            type="button"
            class="btn btn-danger"
            style={{ marginRight: 'auto' }}
            onClick={handleDelete}
          >
            {tr('Удалить тему', 'Delete Theme')}
          </button>
        )}
        <button type="button" class="btn" onClick={() => onClose?.()}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          data-theme-builder-save
          onClick={handleSave}
        >
          {editingTheme
            ? tr('Обновить тему', 'Update Theme')
            : tr('Сохранить тему', 'Save Theme')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openThemeBuilderModal(opts?: {
  editingTheme?: TachyonThemeDefinition | null;
  openJsonInitially?: boolean;
  onSaved?: (theme: TachyonThemeDefinition) => void;
  onDeleted?: (id: string) => void;
}): string {
  let modalId = '';
  modalId = openModal({
    id: 'tachyon-theme-builder-modal',
    title: opts?.editingTheme
      ? tr('Редактирование темы', 'Edit Custom Theme')
      : tr('Конструктор своей темы', 'Custom Theme Builder'),
    size: 'lg',
    content: (
      <ThemeBuilderModalContent
        editingTheme={opts?.editingTheme}
        openJsonInitially={opts?.openJsonInitially}
        onSaved={opts?.onSaved}
        onDeleted={opts?.onDeleted}
        onClose={() => {
          if (modalId) closeModal(modalId);
        }}
      />
    ),
  });
  return modalId;
}
