import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DashboardLayoutEditor } from '../../components/DashboardLayoutEditor';
import { ModalActions } from '../../components/Modal';
import { DASHBOARD_PRESETS, type CatalogWidgetPlacement } from '../../helpers/dashboardCatalog';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import {
  asString,
  loadSectionTypeFilter,
  parseDashboardLayout,
  saveSectionTypeFilter,
  type DashboardLayoutConfig,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
} from './helpers';

const ICON_PRESETS: ReadonlyArray<{ key: string; label?: string; domain: string; color: string; path: string }> = [
  { key: 'shield', domain: '', color: '#3b82f6', path: 'M12 2l7 4v6c0 5-3.5 9.5-7 10-3.5-.5-7-5-7-10V6l7-4z' },
  { key: 'globe', domain: '', color: '#10b981', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm-9 10h18M12 2a15 15 0 010 20M12 2a15 15 0 000 20' },
  { key: 'zap', domain: '', color: '#f59e0b', path: 'M13 2L3 14h9l-1 8 10-12h-9l1-8z' },
  { key: 'youtube', label: 'YouTube', domain: 'youtube.com', color: '#ef4444', path: 'M10 8l6 4-6 4V8zM3 7a3 3 0 013-3h12a3 3 0 013 3v10a3 3 0 01-3 3H6a3 3 0 01-3-3V7z' },
  { key: 'discord', label: 'Discord', domain: 'discord.com', color: '#6366f1', path: 'M8 10h.01M16 10h.01M4 7c3-2 13-2 16 0v10c-3 2-13 2-16 0V7z' },
  { key: 'telegram', label: 'Telegram', domain: 'telegram.org', color: '#0ea5e9', path: 'M22 2L11 13M22 2l-7 20-4-9-9-4 20-7z' },
  { key: 'openai', label: 'ChatGPT / OpenAI', domain: 'openai.com', color: '#14b8a6', path: 'M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z' },
  { key: 'claude', label: 'Claude', domain: 'claude.ai', color: '#d97706', path: 'M12 3l3 7 7 2-7 2-3 7-3-7-7-2 7-2 3-7z' },
  { key: 'gemini', label: 'Gemini / Google AI', domain: 'gemini.google.com', color: '#3b82f6', path: 'M12 2c1 5.5 4.5 9 10 10-5.5 1-9 4.5-10 10-1-5.5-4.5-9-10-10 5.5-1 9-4.5 10-10z' },
  { key: 'instagram', label: 'Instagram / Meta', domain: 'instagram.com', color: '#e11d48', path: 'M7 3h10a4 4 0 014 4v10a4 4 0 01-4 4H7a4 4 0 01-4-4V7a4 4 0 014-4zm9.5 4.5h.01M12 9a3 3 0 100 6 3 3 0 000-6z' },
  { key: 'x', label: 'X / Twitter', domain: 'x.com', color: '#64748b', path: 'M4 4l16 16M20 4L4 20' },
  { key: 'tiktok', label: 'TikTok', domain: 'tiktok.com', color: '#ec4899', path: 'M9 12a4 4 0 104 4V4a5 5 0 005 5' },
  { key: 'github', label: 'GitHub', domain: 'github.com', color: '#64748b', path: 'M12 2a10 10 0 00-3 19.5M12 2a10 10 0 013 19.5M9 19v-3c0-1 .5-2 1.5-2.5' },
  { key: 'netflix', label: 'Netflix', domain: 'netflix.com', color: '#dc2626', path: 'M7 4v16M17 4v16M7 4l10 16' },
  { key: 'twitch', label: 'Twitch', domain: 'twitch.tv', color: '#9333ea', path: 'M4 4h16v11l-4 4h-4l-3 3v-3H4V4zm6 4v4m4-4v4' },
  { key: 'spotify', label: 'Spotify', domain: 'spotify.com', color: '#22c55e', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm-5 7c4-1 7-1 10 1m-9 3c3-1 6-1 8 1m-7 3c2-1 4-1 6 1' },
  { key: 'steam', label: 'Steam', domain: 'store.steampowered.com', color: '#2563eb', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm0 6a4 4 0 100 8 4 4 0 000-8z' },
  { key: 'roblox', label: 'Roblox', domain: 'roblox.com', color: '#0ea5e9', path: 'M6 4l14 4-4 12L2 16 6 4zm4 6l4 1-1 3-4-1 1-3z' },
];

const PREFIX_COLOR_PRESETS: ReadonlyArray<{ bg: string; fg: string; label: string }> = [
  { bg: '#2563eb', fg: '#ffffff', label: 'Blue' },
  { bg: '#10b981', fg: '#052e16', label: 'Green' },
  { bg: '#f59e0b', fg: '#1c1917', label: 'Amber' },
  { bg: '#ef4444', fg: '#ffffff', label: 'Red' },
  { bg: '#64748b', fg: '#ffffff', label: 'Slate' },
];

function SectionIconPickerBody({ section, onSaved }: { section: Pick<DashboardSectionItem, 'id' | 'label'>; onSaved?: () => void }) {
  const list = appStore.getState().store?.sections;
  const raw = (Array.isArray(list) ? (list as JsonRecord[]) : []).find((s) => asString(s.id) === section.id) ?? {};
  const [icon, setIcon] = useState(asString(raw.icon));
  const [domain, setDomain] = useState(asString(raw.icon_domain));
  const [prefixText, setPrefixText] = useState(asString(raw.prefix_text));
  const [prefixBg, setPrefixBg] = useState(asString(raw.prefix_bg, '#2563eb'));
  const [prefixColor, setPrefixColor] = useState(asString(raw.prefix_color, '#ffffff'));
  const [saving, setSaving] = useState(false);

  const activePreset = ICON_PRESETS.find((p) => p.key === icon);

  const save = async () => {
    setSaving(true);
    try {
      await endpoints.sections.save({
        ...raw,
        id: section.id,
        icon: icon.trim(),
        icon_domain: domain.trim(),
        prefix_text: prefixText.trim(),
        prefix_bg: prefixBg.trim(),
        prefix_color: prefixColor.trim(),
      });
      appStore.setState({ store: await endpoints.store.get() });
      showToast(tr('Иконка обновлена', 'Icon updated'), 'success');
      onSaved?.();
      closeModal('section-icon-picker');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack" data-section-icon-picker>
      <div
        class="ty-row"
        data-icon-preview-box
        style={{
          gap: '12px',
          padding: '10px 12px',
          borderRadius: 'var(--r-btn)',
          border: '1px solid var(--border)',
          background: 'var(--bg)',
          alignItems: 'center',
        }}
      >
        <div
          style={{
            width: '36px',
            height: '36px',
            borderRadius: '8px',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            background: prefixText.trim() ? prefixBg : 'var(--surface)',
            color: prefixText.trim() ? prefixColor : (activePreset?.color ?? 'var(--text)'),
            border: '1px solid var(--border)',
            fontWeight: 700,
            fontSize: '12px',
          }}
        >
          {prefixText.trim() ? (
            prefixText.trim().slice(0, 3).toUpperCase()
          ) : (
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d={activePreset?.path ?? ICON_PRESETS[0].path} />
            </svg>
          )}
        </div>
        <div class="ty-stack" style={{ gap: '2px' }}>
          <strong>{section.label}</strong>
          <span class="ty-muted mono" style={{ fontSize: '11.5px' }}>
            {prefixText.trim()
              ? `${tr('Префикс', 'Prefix')}: ${prefixText.trim()}`
              : domain.trim() || icon.trim() || tr('Векторная иконка по умолчанию (SVG)', 'Default vector icon (SVG)')}
          </span>
        </div>
      </div>

      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class={`btn btn-sm${!icon && !domain ? ' btn-primary' : ''}`}
          data-auto-rules-icon
          onClick={() => { setIcon(''); setDomain(''); }}
        >
          {tr('Авто (по правилам)', 'Auto (by rules)')}
        </button>
        <button
          type="button"
          class={`btn btn-sm${icon === 'svg' || (!icon && !domain && !prefixText) ? ' btn-primary' : ''}`}
          data-default-svg-icon
          onClick={() => { setIcon(''); setDomain(''); setPrefixText(''); }}
        >
          {tr('Векторная иконка по умолчанию (SVG)', 'Default vector icon (SVG)')}
        </button>
      </div>

      <div class="tachyon-icon-preset-grid">
        {ICON_PRESETS.map((preset) => (
          <button
            key={preset.key}
            type="button"
            class={`btn btn-sm${icon === preset.key && domain === preset.domain ? ' btn-primary' : ''}`}
            style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}
            onClick={() => { setIcon(preset.key); setDomain(preset.domain); }}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke={preset.color} stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d={preset.path} />
            </svg>
            <span>{preset.label ?? preset.key}</span>
          </button>
        ))}
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Домен иконки', 'Icon domain')}</span>
          <input class="ty-input mono" placeholder="youtube.com" value={domain} onInput={(ev) => setDomain((ev.currentTarget as HTMLInputElement).value)} />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Ключ иконки', 'Icon key')}</span>
          <input class="ty-input mono" placeholder="shield" value={icon} onInput={(ev) => setIcon((ev.currentTarget as HTMLInputElement).value)} />
        </label>
      </div>

      <div class="ty-stack" style={{ gap: '6px' }}>
        <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Текстовый префикс и цвета', 'Badge prefix & colors')}</span>
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          <input
            class="ty-input mono"
            data-icon-prefix-text
            style={{ width: '90px' }}
            maxLength={4}
            placeholder="EU"
            value={prefixText}
            onInput={(ev) => setPrefixText((ev.currentTarget as HTMLInputElement).value)}
          />
          <label class="ty-row" style={{ gap: '4px', fontSize: '11.5px' }}>
            <span>BG</span>
            <input type="color" value={prefixBg} onInput={(ev) => setPrefixBg((ev.currentTarget as HTMLInputElement).value)} />
          </label>
          <label class="ty-row" style={{ gap: '4px', fontSize: '11.5px' }}>
            <span>FG</span>
            <input type="color" value={prefixColor} onInput={(ev) => setPrefixColor((ev.currentTarget as HTMLInputElement).value)} />
          </label>
          {PREFIX_COLOR_PRESETS.map((p) => (
            <button
              key={p.bg}
              type="button"
              class="btn btn-sm"
              style={{ background: p.bg, color: p.fg, borderColor: 'transparent', padding: '2px 8px' }}
              onClick={() => { setPrefixBg(p.bg); setPrefixColor(p.fg); }}
            >
              {p.label}
            </button>
          ))}
        </div>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => { setIcon(''); setDomain(''); setPrefixText(''); }}>{tr('Сбросить', 'Reset')}</button>
        <button type="button" class="btn" onClick={() => closeModal('section-icon-picker')}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void save()}>{tr('Сохранить', 'Save')}</button>
      </ModalActions>
    </div>
  );
}

export function openSectionIconPickerModal(section: Pick<DashboardSectionItem, 'id' | 'label'>, onSaved?: () => void): void {
  openModal({
    id: 'section-icon-picker',
    title: `${tr('Иконка', 'Icon')}: ${section.label}`,
    size: 'md',
    content: <SectionIconPickerBody section={section} onSaved={onSaved} />,
  });
}

function DashboardCustomizeModalBody({
  onLayoutUpdated,
  onSectionTypesUpdated,
}: {
  onLayoutUpdated?: (cfg: DashboardLayoutConfig) => void;
  onSectionTypesUpdated?: (next: DashboardSectionTypeFilter) => void;
}) {
  const [layout, setLayout] = useState<DashboardLayoutConfig>(() =>
    parseDashboardLayout(appStore.getState().uiPrefs),
  );
  const [sectionTypes, setSectionTypes] = useState<DashboardSectionTypeFilter>(() =>
    loadSectionTypeFilter(),
  );

  const commitLayout = (next: DashboardLayoutConfig) => {
    setLayout(next);
    const curPrefs = appStore.getState().uiPrefs;
    appStore.setState({
      uiPrefs: {
        ...curPrefs,
        dashboard_layout: next as unknown as JsonRecord,
      },
    });
    void endpoints.prefs
      .save({ dashboard_layout: next as unknown as JsonRecord })
      .catch(() => undefined);
    onLayoutUpdated?.(next);
  };

  const pickPreset = (presetId: string) => {
    const def = DASHBOARD_PRESETS.find((p) => p.id === presetId) ?? DASHBOARD_PRESETS[0];
    commitLayout({
      preset: def.id,
      widgets: def.widgets.map((w) => ({ ...w })),
    });
  };

  const updateWidget = (idx: number, patch: Partial<CatalogWidgetPlacement>) => {
    const nextWidgets = layout.widgets.map((w, i) =>
      i === idx ? ({ ...w, ...patch } as DashboardLayoutConfig['widgets'][number]) : w,
    );
    commitLayout({ preset: 'custom', widgets: nextWidgets });
  };

  const moveWidget = (idx: number, dir: -1 | 1) => {
    const target = idx + dir;
    if (target < 0 || target >= layout.widgets.length) return;
    const nextWidgets = [...layout.widgets];
    [nextWidgets[idx], nextWidgets[target]] = [nextWidgets[target], nextWidgets[idx]];
    commitLayout({ preset: 'custom', widgets: nextWidgets });
  };

  const reorderWidget = (fromIdx: number, toIdx: number) => {
    if (
      fromIdx < 0 ||
      toIdx < 0 ||
      fromIdx >= layout.widgets.length ||
      toIdx >= layout.widgets.length ||
      fromIdx === toIdx
    ) {
      return;
    }
    const nextWidgets = [...layout.widgets];
    const [moved] = nextWidgets.splice(fromIdx, 1);
    nextWidgets.splice(toIdx, 0, moved);
    commitLayout({ preset: 'custom', widgets: nextWidgets });
  };

  return (
    <div class="tachyon-dash-customize-modal ty-stack" data-dashboard-customize-modal>
      <DashboardLayoutEditor
        preset={layout.preset}
        widgets={layout.widgets}
        presetAttr="modal"
        sectionTypes={sectionTypes}
        onPickPreset={pickPreset}
        onUpdateWidget={updateWidget}
        onMoveWidget={moveWidget}
        onReorderWidget={reorderWidget}
        onChangeSectionTypes={(next) => {
          setSectionTypes(next);
          saveSectionTypeFilter(next);
          onSectionTypesUpdated?.(next);
        }}
      />
      <ModalActions>
        <button
          type="button"
          class="btn"
          style={{ marginRight: 'auto' }}
          onClick={() => {
            pickPreset('standard');
            closeModal('dashboard-customize');
          }}
        >
          {tr('Сбросить к стандартному', 'Reset to Standard')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => closeModal('dashboard-customize')}
        >
          {tr('Готово', 'Done')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openDashboardCustomizeModal(
  onLayoutUpdated?: (cfg: DashboardLayoutConfig) => void,
  onSectionTypesUpdated?: (next: DashboardSectionTypeFilter) => void,
): void {
  openModal({
    id: 'dashboard-customize',
    title: tr('Настройка виджетов и пресетов дашборда', 'Dashboard Widgets & Presets Setup'),
    size: 'xl',
    content: (
      <DashboardCustomizeModalBody
        onLayoutUpdated={onLayoutUpdated}
        onSectionTypesUpdated={onSectionTypesUpdated}
      />
    ),
  });
}
