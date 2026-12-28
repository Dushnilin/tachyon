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

const ICON_PRESETS: readonly string[] = [
  'shield:', 'globe:', 'zap:', 'youtube:youtube.com', 'discord:discord.com',
  'telegram:telegram.org', 'openai:openai.com', 'github:github.com',
  'netflix:netflix.com', 'twitch:twitch.tv', 'spotify:spotify.com',
  'steam:store.steampowered.com',
];

function SectionIconPickerBody({ section, onSaved }: { section: Pick<DashboardSectionItem, 'id' | 'label'>; onSaved?: () => void }) {
  const list = appStore.getState().store?.sections;
  const raw = (Array.isArray(list) ? (list as JsonRecord[]) : []).find((s) => asString(s.id) === section.id) ?? {};
  const [icon, setIcon] = useState(asString(raw.icon));
  const [domain, setDomain] = useState(asString(raw.icon_domain));
  const [saving, setSaving] = useState(false);

  const save = async () => {
    setSaving(true);
    try {
      await endpoints.sections.save({ ...raw, id: section.id, icon: icon.trim(), icon_domain: domain.trim() });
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
      <div class="tachyon-icon-preset-grid">
        {ICON_PRESETS.map((entry) => {
          const [k, d] = entry.split(':');
          return (
            <button
              key={k}
              type="button"
              class={`btn btn-sm${icon === k && domain === d ? ' btn-primary' : ''}`}
              onClick={() => { setIcon(k); setDomain(d); }}
            >
              {k}
            </button>
          );
        })}
      </div>
      <input class="ty-input mono" placeholder="youtube.com" value={domain} onInput={(ev) => setDomain((ev.currentTarget as HTMLInputElement).value)} />
      <input class="ty-input mono" placeholder="shield" value={icon} onInput={(ev) => setIcon((ev.currentTarget as HTMLInputElement).value)} />
      <ModalActions>
        <button type="button" class="btn" onClick={() => { setIcon(''); setDomain(''); }}>{tr('Сбросить', 'Reset')}</button>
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
