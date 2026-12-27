import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { confirmDialog } from '../../components/ConfirmDialog';
import { tr, useLang } from '../../i18n';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import { showToast } from '../../store/toastStore';
import type { ScreenProps } from '../../shell/screenRegistry';
import '../../styles/settings.css';
import { openUpdateProgressModal } from './UpdateProgressModal';
import {
  copyToClipboard,
  openEditionSwitchModal,
  openReleaseNotesModal,
  openVersionPickerModal,
} from './UpdatesModals';

interface ComponentInfo {
  id: string;
  title: string;
  currentVersion: string;
  latestVersion: string;
  status: string;
  repo: string;
  backupVersion: string;
  canRollback: boolean;
  currentSha: string;
  latestSha: string;
  prerelease: boolean;
  releaseNotes: string;
  releaseUrl: string;
  fixed?: boolean;
}

interface SafeUpdateState {
  pending: boolean;
  remaining_secs: number;
  safe_update_enabled: boolean;
  safe_update_confirm_mins: 5 | 10 | 15;
  preflightErrors: string[];
  preflightWarnings: string[];
  state?: {
    component?: string;
    previous_version?: string;
    target_version?: string;
  } | null;
}

function formatCountdown(secs: number): string {
  const safe = Math.max(0, Math.floor(secs));
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

function normalizeConfirmMins(raw: unknown): 5 | 10 | 15 {
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return 10;
  if (n <= 7) return 5;
  if (n <= 12) return 10;
  return 15;
}

function isOutdatedStatus(status: string): boolean {
  return status === 'outdated' || status === 'outdated_same_release';
}

export default function UpdatesView(_props: ScreenProps) {
  useLang();
  useDraft();
  const edition = useAppSelector((s) => s.edition);
  const sysInfo = useAppSelector((s) => s.bootstrap?.system ?? {});
  const statusInfo = useAppSelector((s) => s.status ?? {});
  const channel = String(
    draftStore.getField('settings', 'component_update_channel') ?? 'auto',
  );

  const [checking, setChecking] = useState(false);
  const [busyComp, setBusyComp] = useState<string | null>(null);
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [editionBusy, setEditionBusy] = useState(false);
  const [editionMeta, setEditionMeta] = useState<Record<string, unknown> | null>(null);
  const [safeUpdate, setSafeUpdate] = useState<SafeUpdateState | null>(null);
  const [components, setComponents] = useState<ComponentInfo[]>([
    {
      id: 'tachyon',
      title: 'Tachyon',
      currentVersion: String(sysInfo.tachyon_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_latest_version ?? ''),
      status: 'unknown',
      repo: 'Dushnilin/tachyon',
      backupVersion: '',
      canRollback: false,
      currentSha: '',
      latestSha: '',
      prerelease: false,
      releaseNotes: '',
      releaseUrl: '',
      fixed: true,
    },
    {
      id: 'tachyon-core',
      title: 'Tachyon Core',
      currentVersion: String(sysInfo.tachyon_core_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_core_latest_version ?? ''),
      status: 'unknown',
      repo: 'Dushnilin/tachyon-core',
      backupVersion: '',
      canRollback: false,
      currentSha: '',
      latestSha: '',
      prerelease: false,
      releaseNotes: '',
      releaseUrl: '',
      fixed: true,
    },
  ]);

  const applyCheckData = useCallback((resp: Record<string, unknown>) => {
    const compList = Array.isArray(resp.components)
      ? (resp.components as Array<Record<string, unknown>>)
      : [];
    const findComp = (id: string) => compList.find((c) => c && c.id === id);

    const parseEntry = (
      id: string,
      title: string,
      fallbackVer: unknown,
      fallbackLatest: unknown,
      fallbackRepo: string,
      fixed = false,
    ): ComponentInfo => {
      const entry = findComp(id);
      const currentVersion = String(entry?.version ?? fallbackVer ?? '—').trim() || '—';
      const latestVersion = String(entry?.latest ?? fallbackLatest ?? '').trim();
      const rawStatus = String(entry?.status ?? '').trim();
      const currentSha = String(entry?.current_sha ?? '').trim();
      const latestSha = String(entry?.latest_sha ?? '').trim();
      const status = rawStatus
        ? rawStatus
        : latestVersion && currentVersion !== '—' && latestVersion !== currentVersion
          ? 'outdated'
          : currentSha && latestSha && currentSha.slice(0, 7) !== latestSha.slice(0, 7)
            ? 'outdated_same_release'
            : latestVersion && currentVersion === latestVersion
              ? 'latest'
              : 'unknown';
      const prerelease =
        Boolean(entry?.prerelease) || /-(beta|rc|alpha)/i.test(latestVersion);
      return {
        id,
        title: String(entry?.name ?? title),
        currentVersion,
        latestVersion,
        status,
        repo: String(entry?.repo ?? fallbackRepo),
        backupVersion: String(entry?.backup_version ?? '').trim(),
        canRollback: Boolean(entry?.can_rollback),
        currentSha,
        latestSha,
        prerelease,
        releaseNotes: String(entry?.release_notes ?? entry?.body ?? ''),
        releaseUrl: String(entry?.release_url ?? ''),
        fixed,
      };
    };

    const next: ComponentInfo[] = [
      parseEntry('tachyon', 'Tachyon', resp.orchestrator_version, resp.orchestrator_latest, 'Dushnilin/tachyon', true),
      parseEntry('tachyon-core', 'Tachyon Core', resp.core_installed, resp.core_latest, 'Dushnilin/tachyon-core', true),
    ];

    for (const extra of compList) {
      const id = String(extra?.id ?? '').trim();
      if (!id || id === 'tachyon' || id === 'tachyon-core') continue;
      next.push(
        parseEntry(id, String(extra?.name ?? id), extra?.version, extra?.latest, String(extra?.repo ?? ''), false),
      );
    }
    setComponents(next);
  }, []);

  const checkUpdates = useCallback(async () => {
    setChecking(true);
    try {
      const resp = await endpoints.updates.check();
      applyCheckData(resp);
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Ошибка проверки обновлений', 'Update check failed'),
        'error',
      );
    } finally {
      setChecking(false);
    }
  }, [applyCheckData]);

  const refreshSafeUpdate = useCallback(async () => {
    try {
      const st = await endpoints.updates.safeUpdateStatus();
      const preflight =
        st.preflight && typeof st.preflight === 'object'
          ? (st.preflight as Record<string, unknown>)
          : null;
      const errors = Array.isArray(preflight?.errors)
        ? (preflight!.errors as unknown[]).map((w) => String(w)).filter(Boolean)
        : [];
      const warnings = Array.isArray(preflight?.warnings)
        ? (preflight!.warnings as unknown[]).map((w) => String(w)).filter(Boolean)
        : [];
      setSafeUpdate({
        pending: Boolean(st.pending),
        remaining_secs: Number(st.remaining_secs ?? 0),
        safe_update_enabled: Boolean(st.safe_update_enabled),
        safe_update_confirm_mins: normalizeConfirmMins(st.safe_update_confirm_mins),
        preflightErrors: errors,
        preflightWarnings: warnings,
        state: (st.state as SafeUpdateState['state']) ?? null,
      });
    } catch {
      setSafeUpdate(null);
    }
  }, []);

  useEffect(() => {
    void checkUpdates();
    void refreshSafeUpdate();
    const target = edition === 'light' ? 'full' : 'light';
    endpoints.updates
      .editionPreflight(target, false)
      .then((res) => setEditionMeta(res))
      .catch(() => undefined);
  }, [checkUpdates, refreshSafeUpdate, edition]);

  useEffect(() => {
    if (!safeUpdate?.pending || safeUpdate.remaining_secs <= 0) return;
    const timer = window.setInterval(() => {
      setSafeUpdate((prev) =>
        prev && prev.pending
          ? { ...prev, remaining_secs: Math.max(0, prev.remaining_secs - 1) }
          : prev,
      );
    }, 1000);
    return () => window.clearInterval(timer);
  }, [safeUpdate?.pending, safeUpdate?.remaining_secs]);

  useEffect(() => {
    if (!openMenuId) return;
    const onDocClick = () => setOpenMenuId(null);
    document.addEventListener('click', onDocClick);
    return () => document.removeEventListener('click', onDocClick);
  }, [openMenuId]);

  const persistSafeUpdateSetting = async (patch: {
    safe_update_enabled?: boolean;
    safe_update_confirm_mins?: 5 | 10 | 15;
  }) => {
    setSafeUpdate((prev) =>
      prev
        ? {
            ...prev,
            ...(patch.safe_update_enabled !== undefined
              ? { safe_update_enabled: patch.safe_update_enabled }
              : {}),
            ...(patch.safe_update_confirm_mins !== undefined
              ? { safe_update_confirm_mins: patch.safe_update_confirm_mins }
              : {}),
          }
        : prev,
    );
    try {
      await endpoints.config.saveSettings(patch);
      await refreshSafeUpdate();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка сохранения настройки', 'Failed to save setting'),
        'error',
      );
    }
  };

  const handleChannelChange = async (nextChannel: string) => {
    draftStore.setField('settings', 'component_update_channel', nextChannel);
    try {
      await endpoints.config.saveSettings({ component_update_channel: nextChannel });
    } catch {
      // Keep local draft value updated even if auto-save fails offline.
    }
    void checkUpdates();
  };

  const runAction = async (
    comp: ComponentInfo,
    action: 'update' | 'reinstall' | 'rollback',
  ) => {
    if (action === 'reinstall') {
      const confirmed = await confirmDialog({
        title: tr(`Переустановить ${comp.title}?`, `Reinstall ${comp.title}?`),
        message: tr(
          'Пакет будет загружен и установлен повторно поверх текущей версии.',
          'The package will be downloaded and reinstalled over the current version.',
        ),
        confirmLabel: tr('Переустановить', 'Reinstall'),
      });
      if (!confirmed) return;
    }
    setBusyComp(comp.id);
    try {
      const resp = await endpoints.components.action({
        component: comp.id,
        action,
      });
      const resultObj =
        resp.result && typeof resp.result === 'object'
          ? (resp.result as Record<string, unknown>)
          : null;
      openUpdateProgressModal({
        component: comp.id,
        action,
        jobId: typeof resp.job_id === 'string' ? resp.job_id : undefined,
        releaseUrl: comp.releaseUrl || undefined,
        reloadOnComplete: comp.id === 'tachyon',
        result: resultObj,
        initialMessage: String(resultObj?.message ?? resp.message ?? ''),
      });
      await refreshSafeUpdate();
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Ошибка запуска обновления', 'Failed to start update'),
        'error',
      );
    } finally {
      setBusyComp(null);
    }
  };

  const handleInstallVersion = async (
    comp: ComponentInfo,
    tag: string,
    releaseUrl?: string,
  ) => {
    setBusyComp(comp.id);
    try {
      const resp = await endpoints.components.installVersion({
        component: comp.id,
        tag,
      });
      openUpdateProgressModal({
        component: comp.id,
        action: `install ${tag}`,
        jobId: typeof resp.job_id === 'string' ? resp.job_id : undefined,
        useComponentJobStatus: true,
        releaseUrl,
        reloadOnComplete: comp.id === 'tachyon',
        initialMessage: String(resp.message ?? ''),
      });
      await refreshSafeUpdate();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка установки версии', 'Install failed'),
        'error',
      );
    } finally {
      setBusyComp(null);
    }
  };

  const handleUpdateAll = async () => {
    const outdatedList = components.filter((c) => isOutdatedStatus(c.status));
    if (outdatedList.length === 0) return;
    for (const comp of outdatedList) {
      await runAction(comp, 'update');
    }
  };

  const handleRequestEditionSwitch = async (target: 'full' | 'light', syncCoreOnly = false) => {
    if (editionBusy) return;
    setEditionBusy(true);
    try {
      const preflight = await endpoints.updates.editionPreflight(target, true);
      openEditionSwitchModal({
        currentEdition: edition === 'light' ? 'light' : 'full',
        targetEdition: target,
        preflight,
        onConfirm: (withCore) => {
          void (async () => {
            try {
              const res = await endpoints.updates.switchEdition(
                target,
                syncCoreOnly ? true : withCore,
              );
              openUpdateProgressModal({
                component: 'tachyon',
                action: `edition → ${target}`,
                jobId: typeof res.job_id === 'string' ? res.job_id : undefined,
                useComponentJobStatus: true,
                reloadOnComplete: true,
                initialMessage: String(res.message ?? ''),
              });
            } catch (err) {
              showToast(
                err instanceof Error ? err.message : tr('Ошибка переключения редакции', 'Edition switch failed'),
                'error',
              );
            }
          })();
        },
      });
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка проверки готовности', 'Preflight failed'),
        'error',
      );
    } finally {
      setEditionBusy(false);
    }
  };

  const handleSafeConfirm = async () => {
    try {
      await endpoints.updates.safeUpdateConfirm();
      await refreshSafeUpdate();
      showToast(tr('Обновление подтверждено', 'Update confirmed'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка подтверждения', 'Confirm failed'), 'error');
    }
  };

  const handleSafeRollback = async () => {
    const ok = await confirmDialog({
      title: tr('Откатить обновление?', 'Rollback update?'),
      message: tr(
        'Будет восстановлена предыдущая версия компонента.',
        'The previous component version will be restored.',
      ),
      confirmLabel: tr('Откатить', 'Rollback'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.updates.safeUpdateRollback();
      await refreshSafeUpdate();
      showToast(tr('Откат выполнен', 'Rollback completed'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка отката', 'Rollback failed'), 'error');
    }
  };

  const runListsUpdate = async () => {
    setBusyComp('lists');
    try {
      const resp = await endpoints.updates.run({ target: 'lists' });
      const resultObj =
        resp.result && typeof resp.result === 'object'
          ? (resp.result as Record<string, unknown>)
          : null;
      openUpdateProgressModal({
        component: 'lists',
        action: 'update',
        jobId: typeof resp.job_id === 'string' ? resp.job_id : undefined,
        result: resultObj,
      });
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка обновления списков', 'List update failed'), 'error');
    } finally {
      setBusyComp(null);
    }
  };

  const hiddenTabsRaw = draftStore.getField('settings', 'hidden_tabs');
  const hiddenTabs = Array.isArray(hiddenTabsRaw) ? (hiddenTabsRaw as string[]) : [];
  const visibleComponents = components.filter((c) => {
    if (c.fixed) return true;
    return !hiddenTabs.includes(`comp:${c.id}`);
  });

  const outdatedCount = visibleComponents.filter((c) => isOutdatedStatus(c.status)).length;
  const coreEdition = (
    String((statusInfo as Record<string, unknown>).core_edition ?? '').trim() ||
    String(editionMeta?.current_core_edition ?? '').trim() ||
    String(sysInfo.core_edition ?? '').trim()
  ).toLowerCase();
  const normalizedPanelEdition = edition === 'light' ? 'light' : 'full';
  const coreMismatch = Boolean(
    sysInfo.core_edition_mismatch ||
      (coreEdition && coreEdition !== 'unknown' && coreEdition !== normalizedPanelEdition),
  );
  const rawPreserved = editionMeta?.preserved_full_config ?? sysInfo.preserved_full_config;
  const preservedCfg =
    edition === 'light' && rawPreserved && typeof rawPreserved === 'object'
      ? (rawPreserved as Record<string, unknown>)
      : null;

  const summaryPill = checking
    ? tr('Проверка…', 'Checking…')
    : outdatedCount > 0
      ? tr(`Доступно обновлений: ${outdatedCount}`, `${outdatedCount} updates available`)
      : tr('Всё актуально', 'All up to date');

  return (
    <section class="card ty-stack" data-screen="updates">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
        <div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap', marginBottom: '4px' }}>
            <div class="card-title" style={{ marginBottom: 0 }}>
              {tr('Компоненты и ядро', 'Components & Core')}
            </div>
            <span class="tachyon-stream-tag" data-updates-summary-pill>
              {summaryPill}
            </span>
          </div>
          <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
            {tr(
              'Проверка версий, безопасное обновление с подтверждением и переключение редакций.',
              'Version checks, safe update confirmation, and edition switching.',
            )}
          </p>
        </div>
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          <select
            id="ty-updates-channel"
            class="ty-select"
            style={{
              width: 'auto',
              minHeight: '30px',
              padding: '4px 30px 4px 10px',
              fontSize: '12px',
            }}
            aria-label={tr('Канал обновлений', 'Update channel')}
            value={channel}
            onChange={(e) =>
              void handleChannelChange((e.currentTarget as HTMLSelectElement).value)
            }
          >
            <option value="auto">{tr('Авто', 'Auto')}</option>
            <option value="stable">{tr('Stable', 'Stable')}</option>
            <option value="beta">{tr('Beta / RC', 'Beta / RC')}</option>
          </select>
          {outdatedCount >= 2 && (
            <button
              type="button"
              class="btn btn-sm btn-primary"
              disabled={busyComp !== null}
              onClick={() => void handleUpdateAll()}
            >
              {tr('Обновить все', 'Update all')} ({outdatedCount})
            </button>
          )}
          <button
            type="button"
            class="btn btn-sm btn-primary"
            disabled={checking}
            onClick={() => void checkUpdates()}
          >
            {checking
              ? tr('Проверка…', 'Checking…')
              : tr('Проверить обновления', 'Check updates')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={busyComp === 'lists'}
            onClick={() => void runListsUpdate()}
          >
            {tr('Обновить списки (.trs)', 'Update lists (.trs)')}
          </button>
        </div>
      </div>

      {/* Persistent Safe Update settings */}
      <div class="tachyon_updates-page__component" data-safe-update-settings>
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
          <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px', fontWeight: 500 }}>
            <input
              type="checkbox"
              data-safe-update-toggle
              checked={Boolean(safeUpdate?.safe_update_enabled)}
              onChange={(e) =>
                void persistSafeUpdateSetting({
                  safe_update_enabled: (e.currentTarget as HTMLInputElement).checked,
                })
              }
            />
            {tr('Безопасное обновление (commit-confirm)', 'Safe update (commit-confirm)')}
          </label>
          <label class="ty-row" style={{ gap: '8px', fontSize: '12px' }}>
            <span class="ty-muted">{tr('Окно подтверждения', 'Confirmation window')}</span>
            <select
              class="ty-select"
              data-safe-update-window
              style={{ width: 'auto', minHeight: '28px', fontSize: '12px', padding: '2px 24px 2px 8px' }}
              value={String(safeUpdate?.safe_update_confirm_mins ?? 10)}
              onChange={(e) =>
                void persistSafeUpdateSetting({
                  safe_update_confirm_mins: normalizeConfirmMins(
                    (e.currentTarget as HTMLSelectElement).value,
                  ),
                })
              }
            >
              <option value="5">5 min</option>
              <option value="10">10 min</option>
              <option value="15">15 min</option>
            </select>
          </label>
        </div>
        {safeUpdate?.preflightErrors && safeUpdate.preflightErrors.length > 0 && (
          <div class="tachyon-auth-error" role="alert" data-safe-update-errors>
            {safeUpdate.preflightErrors.join(' · ')}
          </div>
        )}
        {safeUpdate?.preflightWarnings && safeUpdate.preflightWarnings.length > 0 && (
          <div class="tachyon-ipv6-warning-banner" role="status" data-safe-update-warnings>
            {safeUpdate.preflightWarnings.join(' · ')}
          </div>
        )}
      </div>

      {safeUpdate?.pending && (
        <div
          class="tachyon_updates-page__component"
          style={{ borderColor: 'var(--warn, var(--border-strong))' }}
          data-safe-update-banner
        >
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
            <div class="ty-stack" style={{ gap: '2px' }}>
              <strong style={{ fontSize: '13px' }}>
                {tr('Ожидается подтверждение безопасного обновления', 'Safe update awaiting confirmation')}
              </strong>
              <span class="ty-muted ty-tabnum" style={{ fontSize: '12px' }}>
                {safeUpdate.state?.component ?? 'tachyon'}:{' '}
                {safeUpdate.state?.previous_version ?? '—'} →{' '}
                {safeUpdate.state?.target_version ?? '—'} ·{' '}
                {formatCountdown(safeUpdate.remaining_secs)}
              </span>
            </div>
            <div class="ty-row" style={{ gap: '8px' }}>
              <button type="button" class="btn btn-sm btn-primary" onClick={() => void handleSafeConfirm()}>
                {tr('Подтвердить обновление', 'Confirm update')}
              </button>
              <button type="button" class="btn btn-sm btn-danger" onClick={() => void handleSafeRollback()}>
                {tr('Откатить', 'Rollback')}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Edition Switcher Card */}
      <div class="tachyon_updates-page__component" data-edition-card>
        <div class="tachyon_updates-page__component__header">
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <span class="tachyon_updates-page__component__title">
              {tr('Редакция сборки', 'Build Edition')}
            </span>
            {coreEdition && (
              <span class="tachyon-stream-tag">
                Core: {coreEdition}
              </span>
            )}
            {coreMismatch && (
              <span class="tachyon-prerelease-pill">
                {tr('Несовпадение ядра', 'Core mismatch')}
              </span>
            )}
          </div>
          <div class="ty-row" style={{ gap: '6px' }}>
            {coreMismatch && (
              <button
                type="button"
                class="btn btn-sm"
                disabled={editionBusy}
                onClick={() =>
                  void handleRequestEditionSwitch(edition === 'light' ? 'light' : 'full', true)
                }
              >
                {tr('Синхронизировать ядро', 'Sync core')}
              </button>
            )}
            <div class="tachyon-mode-switcher" role="group" aria-label={tr('Выбор редакции', 'Edition selector')}>
              <button
                type="button"
                data-edition-switch-btn="full"
                disabled={editionBusy}
                class={`tachyon-mode-switcher__btn${edition !== 'light' ? ' is-active' : ''}`}
                onClick={() => {
                  if (edition === 'light') void handleRequestEditionSwitch('full');
                }}
              >
                Full
              </button>
              <button
                type="button"
                data-edition-switch-btn="light"
                disabled={editionBusy}
                class={`tachyon-mode-switcher__btn${edition === 'light' ? ' is-active' : ''}`}
                onClick={() => {
                  if (edition !== 'light') void handleRequestEditionSwitch('light');
                }}
              >
                Light
              </button>
            </div>
          </div>
        </div>
        <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
          {edition === 'light'
            ? tr(
                'Облегчённая сборка без Telegram-бота, Stream, TV-Skip и родительского контроля.',
                'Lightweight build without Telegram bot, Stream, TV-Skip, and parental control.',
              )
            : tr(
                'Полная сборка со всеми модулями, Telegram-ботом, Stream и диагностикой.',
                'Full build with all modules, Telegram bot, Stream, and diagnostics.',
              )}
        </p>
        {preservedCfg && Boolean(preservedCfg.has_preserved) && (
          <div class="tachyon-stream-tags">
            {Number(preservedCfg.servers ?? 0) > 0 && (
              <span class="tachyon-stream-tag">{tr('серверы', 'servers')}: {Number(preservedCfg.servers)}</span>
            )}
            {Number(preservedCfg.profiles ?? 0) > 0 && (
              <span class="tachyon-stream-tag">{tr('профили', 'profiles')}: {Number(preservedCfg.profiles)}</span>
            )}
            {Number(preservedCfg.schedules ?? 0) > 0 && (
              <span class="tachyon-stream-tag">{tr('расписания', 'schedules')}: {Number(preservedCfg.schedules)}</span>
            )}
            {Boolean(preservedCfg.guest_mode_enabled) && (
              <span class="tachyon-stream-tag">{tr('гостевой режим', 'guest mode')}</span>
            )}
            {Boolean(preservedCfg.telegram_enabled) && (
              <span class="tachyon-stream-tag">Telegram</span>
            )}
          </div>
        )}
      </div>

      <div class="tachyon_updates-page__components">
        {visibleComponents.map((comp) => {
          const outdated = isOutdatedStatus(comp.status);
          const sameRelease = comp.status === 'outdated_same_release';
          const dotClass = outdated ? 'is-warn' : comp.status === 'latest' ? 'is-ok' : 'is-muted';
          const isManaged = comp.id === 'tachyon' || comp.id === 'tachyon-core';
          const repoUrl = comp.repo ? `https://github.com/${comp.repo}` : '';
          return (
            <div key={comp.id} class="tachyon_updates-page__component" data-component-card={comp.id}>
              <div class="tachyon_updates-page__component__header">
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  <span class={`tachyon-status-dot-inline ${dotClass}`} />
                  <span class="tachyon_updates-page__component__title">{comp.title}</span>
                  {comp.prerelease && outdated && (
                    <span class="tachyon-prerelease-pill">
                      {comp.latestVersion.toLowerCase().includes('rc') ? 'RC' : 'Beta'}
                    </span>
                  )}
                </div>
                <div class="ty-row" style={{ gap: '6px' }}>
                  {repoUrl && (
                    <a
                      href={repoUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      class="tachyon-stream-tag"
                      title={repoUrl}
                    >
                      GitHub
                    </a>
                  )}
                  <span class="tachyon_updates-page__component__header-version">
                    {comp.currentVersion}
                  </span>
                </div>
              </div>

              <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  {outdated && comp.latestVersion ? (
                    <button
                      type="button"
                      class="tachyon-badge-btn"
                      onClick={() =>
                        openReleaseNotesModal({
                          title: comp.title,
                          tag: comp.latestVersion,
                          body: comp.releaseNotes,
                          releaseUrl: comp.releaseUrl,
                        })
                      }
                    >
                      {sameRelease
                        ? tr(
                            `Новая сборка (${comp.currentSha.slice(0, 7)} → ${comp.latestSha.slice(0, 7)})`,
                            `New build (${comp.currentSha.slice(0, 7)} → ${comp.latestSha.slice(0, 7)})`,
                          )
                        : tr(
                            `Доступна версия ${comp.latestVersion}`,
                            `Update available: ${comp.latestVersion}`,
                          )}
                    </button>
                  ) : (
                    <span class="ty-muted" style={{ fontSize: '12.5px' }}>
                      {comp.status === 'latest'
                        ? tr('Установлена актуальная версия', 'Up to date')
                        : comp.latestVersion
                          ? `${tr('Последняя версия', 'Latest')}: ${comp.latestVersion}`
                          : tr('Статус не определён', 'Status unknown')}
                    </span>
                  )}
                </div>

                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  {isManaged && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-versions-btn={comp.id}
                      disabled={busyComp === comp.id}
                      onClick={() =>
                        openVersionPickerModal({
                          component: comp.id,
                          title: comp.title,
                          currentVersion: comp.currentVersion,
                          onInstall: (tag, url) => void handleInstallVersion(comp, tag, url),
                        })
                      }
                    >
                      {tr('Версии', 'Versions')}
                    </button>
                  )}
                  <button
                    type="button"
                    class={`btn btn-sm ${outdated ? 'btn-primary' : ''}`}
                    disabled={busyComp === comp.id}
                    onClick={() => void runAction(comp, 'update')}
                  >
                    {tr('Обновить', 'Update')}
                  </button>
                  <div class="tachyon-updates-menu-wrap">
                    <button
                      type="button"
                      class="btn btn-sm"
                      aria-label={tr('Дополнительные действия', 'More actions')}
                      onClick={(e) => {
                        e.stopPropagation();
                        setOpenMenuId((prev) => (prev === comp.id ? null : comp.id));
                      }}
                    >
                      ⋯
                    </button>
                    {openMenuId === comp.id && (
                      <div class="tachyon-updates-menu" role="menu">
                        <button
                          type="button"
                          class="tachyon-updates-menu__item"
                          onClick={() => void checkUpdates()}
                        >
                          {tr('Проверить', 'Check')}
                        </button>
                        <button
                          type="button"
                          class="tachyon-updates-menu__item"
                          onClick={() => void runAction(comp, 'reinstall')}
                        >
                          {tr('Переустановить', 'Reinstall')}
                        </button>
                        <button
                          type="button"
                          class="tachyon-updates-menu__item"
                          disabled={!comp.canRollback}
                          onClick={() => void runAction(comp, 'rollback')}
                        >
                          {comp.backupVersion
                            ? tr(`Откатить (${comp.backupVersion})`, `Rollback (${comp.backupVersion})`)
                            : tr('Откатить', 'Rollback')}
                        </button>
                        <button
                          type="button"
                          class="tachyon-updates-menu__item"
                          onClick={() =>
                            openReleaseNotesModal({
                              title: comp.title,
                              tag: comp.latestVersion || comp.currentVersion,
                              body: comp.releaseNotes,
                              releaseUrl: comp.releaseUrl,
                            })
                          }
                        >
                          {tr('Описание релиза', 'Release Notes')}
                        </button>
                        <button
                          type="button"
                          class="tachyon-updates-menu__item"
                          onClick={() =>
                            void copyToClipboard(comp.currentVersion, 'Версия скопирована', 'Version copied')
                          }
                        >
                          {tr('Копировать версию', 'Copy version')}
                        </button>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}
