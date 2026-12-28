import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DashboardLayoutEditor } from '../../components/DashboardLayoutEditor';
import { ModalActions } from '../../components/Modal';
import { DASHBOARD_PRESETS, type CatalogPresetId } from '../../helpers/dashboardCatalog';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import {
  asString,
  computeAutoFullWidgetIds,
  type DashboardLayoutConfig,
  type DashboardPresetId,
  type DashboardSectionItem,
  type DashboardWidgetPlacement,
} from './helpers';

function DashboardCustomizeBody({ initialLayout }: { initialLayout: DashboardLayoutConfig }) {
  const [preset, setPreset] = useState<DashboardPresetId>(initialLayout.preset);
  const [widgets, setWidgets] = useState<DashboardWidgetPlacement[]>(() =>
    initialLayout.widgets.map((w) => ({ ...w })),
  );
  const [saving, setSaving] = useState(false);
  const savedRef = useRef(false);
  const initialLayoutRef = useRef(initialLayout);

  const applyLive = (nextLayout: DashboardLayoutConfig) => {
    appStore.setState({
      uiPrefs: {
        ...appStore.getState().uiPrefs,
        dashboard_layout: nextLayout as unknown as Record<string, unknown>,
      },
    });
  };

  useEffect(() => {
    return () => {
      if (!savedRef.current) {
        applyLive(initialLayoutRef.current);
      }
    };
  }, []);

  const pickPreset = (id: Exclude<CatalogPresetId, 'custom'>) => {
    const def = DASHBOARD_PRESETS.find((p) => p.id === id) ?? DASHBOARD_PRESETS[0];
    const nextWidgets = def.widgets.map((w) => ({ ...w }));
    setPreset(def.id);
    setWidgets(nextWidgets);
    applyLive({ preset: def.id, widgets: nextWidgets });
  };

  const handleCancel = () => {
    applyLive(initialLayout);
    closeModal('dashboard-customize');
  };

  const handleSave = async () => {
    const nextLayout: DashboardLayoutConfig = { preset, widgets };
    setSaving(true);
    try {
      applyLive(nextLayout);
      await endpoints.prefs.save({
        dashboard_layout: nextLayout as unknown as Record<string, unknown>,
      });
      savedRef.current = true;
      showToast(tr('Раскладка сохранена', 'Layout saved'), 'success');
      closeModal('dashboard-customize');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack" data-dashboard-customize-modal>
      <DashboardLayoutEditor
        preset={preset}
        widgets={widgets}
        autoFullIds={computeAutoFullWidgetIds(widgets)}
        presetAttr="modal"
        onPickPreset={pickPreset}
        onUpdateWidget={(idx, patch) => {
          setPreset('custom');
          setWidgets((prev) => {
            const next = prev.map((w, i) => (i === idx ? { ...w, ...patch } : w));
            applyLive({ preset: 'custom', widgets: next });
            return next;
          });
        }}
        onMoveWidget={(idx, dir) => {
          const target = idx + dir;
          if (target < 0 || target >= widgets.length) return;
          setPreset('custom');
          setWidgets((prev) => {
            const next = [...prev];
            [next[idx], next[target]] = [next[target], next[idx]];
            applyLive({ preset: 'custom', widgets: next });
            return next;
          });
        }}
        onReorderWidget={(fromIdx, toIdx) => {
          if (fromIdx === toIdx) return;
          setPreset('custom');
          setWidgets((prev) => {
            const next = [...prev];
            const [moved] = next.splice(fromIdx, 1);
            next.splice(toIdx, 0, moved);
            applyLive({ preset: 'custom', widgets: next });
            return next;
          });
        }}
      />
      <ModalActions>
        <button type="button" class="btn" onClick={() => pickPreset('standard')}>
          {tr('Сбросить', 'Reset')}
        </button>
        <button type="button" class="btn" onClick={handleCancel}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

const ICON_PRESETS: ReadonlyArray<{ key: string; domain: string; color: string; path: string }> = [
  { key: 'shield', domain: '', color: '#3b82f6', path: 'M12 2l7 4v6c0 5-3.5 9.5-7 10-3.5-.5-7-5-7-10V6l7-4z' },
  { key: 'globe', domain: '', color: '#10b981', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm-9 10h18M12 2a15 15 0 010 20M12 2a15 15 0 000 20' },
  { key: 'zap', domain: '', color: '#f59e0b', path: 'M13 2L3 14h9l-1 8 10-12h-9l1-8z' },
  { key: 'youtube', domain: 'youtube.com', color: '#ef4444', path: 'M10 8l6 4-6 4V8zM3 7a3 3 0 013-3h12a3 3 0 013 3v10a3 3 0 01-3 3H6a3 3 0 01-3-3V7z' },
  { key: 'discord', domain: 'discord.com', color: '#6366f1', path: 'M8 10h.01M16 10h.01M4 7c3-2 13-2 16 0v10c-3 2-13 2-16 0V7z' },
  { key: 'telegram', domain: 'telegram.org', color: '#0ea5e9', path: 'M22 2L11 13M22 2l-7 20-4-9-9-4 20-7z' },
  { key: 'openai', domain: 'openai.com', color: '#14b8a6', path: 'M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z' },
  { key: 'github', domain: 'github.com', color: '#64748b', path: 'M12 2a10 10 0 00-3 19.5M12 2a10 10 0 013 19.5M9 19v-3c0-1 .5-2 1.5-2.5' },
  { key: 'netflix', domain: 'netflix.com', color: '#dc2626', path: 'M7 4v16M17 4v16M7 4l10 16' },
  { key: 'twitch', domain: 'twitch.tv', color: '#9333ea', path: 'M4 4h16v11l-4 4h-4l-3 3v-3H4V4zm6 4v4m4-4v4' },
  { key: 'spotify', domain: 'spotify.com', color: '#22c55e', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm-5 7c4-1 7-1 10 1m-9 3c3-1 6-1 8 1m-7 3c2-1 4-1 6 1' },
  { key: 'steam', domain: 'store.steampowered.com', color: '#2563eb', path: 'M12 2a10 10 0 100 20 10 10 0 000-20zm0 6a4 4 0 100 8 4 4 0 000-8z' },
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
          class={`btn btn-sm${!icon && !domain && !prefixText ? ' btn-primary' : ''}`}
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
            <span>{preset.key}</span>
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

export function openDashboardCustomizeModal(currentLayout: DashboardLayoutConfig): void {
  openModal({
    id: 'dashboard-customize',
    title: tr('Настройка дашборда', 'Customize Dashboard'),
    size: 'lg',
    content: <DashboardCustomizeBody initialLayout={currentLayout} />,
  });
}

export function openSectionIconPickerModal(section: Pick<DashboardSectionItem, 'id' | 'label'>, onSaved?: () => void): void {
  openModal({
    id: 'section-icon-picker',
    title: `${tr('Иконка', 'Icon')}: ${section.label}`,
    size: 'md',
    content: <SectionIconPickerBody section={section} onSaved={onSaved} />,
  });
}
