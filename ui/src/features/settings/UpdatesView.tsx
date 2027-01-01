import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { confirmDialog } from '../../components/ConfirmDialog';
import { Switch } from '../../components/Switch';
import { closeModal } from '../../store/modalStore';
import { tr, useLang } from '../../i18n';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import { showToast } from '../../store/toastStore';
import type { ScreenProps } from '../../shell/screenRegistry';
import '../../styles/settings.css';
import { openUpdateProgressModal } from './UpdateProgressModal';
import {
  buildCompareUrl,
  copyToClipboard,
  normalizeCompareCommits,
  openEditionSwitchModal,
  openReleaseNotesModal,
  openVersionPickerModal,
  type CompareCommit,
} from './UpdatesModals';

interface ComponentInfo {
  id: 'tachyon' | 'tachyon-core';
  title: string;
  subtitleRu: string;
  subtitleEn: string;
  currentVersion: string;
  latestVersion: string;
  status: string;
  installed: boolean;
  repo: string;
  backupVersion: string;
  canRollback: boolean;
  currentSha: string;
  latestSha: string;
  compareUrl: string;
  compareCommits: CompareCommit[];
  compareTotalCommits: number;
  edition: string;
  prerelease: boolean;
  releaseNotes: string;
  releaseUrl: string;
}

interface SafeUpdateState {
  pending: boolean;
  remaining_secs: number;
  safe_update_enabled: boolean;
  safe_update_confirm_mins: 5 | 10 | 15;
  preflightReady: boolean;
  preflightErrors: string[];
  preflightWarnings: string[];
  state?: {
    component?: string;
    previous_version?: string;
    target_version?: string;
  } | null;
}

const MANAGED_DEFS: ReadonlyArray<{
  id: 'tachyon' | 'tachyon-core';
  title: string;
  subtitleRu: string;
  subtitleEn: string;
  defaultRepo: string;
}> = [
  {
    id: 'tachyon',
    title: 'Tachyon',
    subtitleRu: 'Панель и сервис управления',
    subtitleEn: 'Web panel and management daemon',
    defaultRepo: 'Dushnilin/tachyon',
  },
  {
    id: 'tachyon-core',
    title: 'Tachyon Core',
    subtitleRu: 'Сетевое ядро маршрутизации',
    subtitleEn: 'Network routing core',
    defaultRepo: 'Dushnilin/tachyon-core',
  },
];

function formatCountdown(secs: number): string {
  const safe = Math.max(0, Math.floor(secs));
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

function formatShortSha(sha: string): string {
  const clean = sha.trim();
  return clean.length >= 7 ? clean.slice(0, 7) : clean;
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

function isNotInstalledVersion(version: string): boolean {
  const v = version.trim().toLowerCase();
  return !v || v === '—' || v === 'not installed';
}

function formatEditionBadge(raw: string): string {
  const low = raw.trim().toLowerCase();
  if (low === 'light') return 'Light';
  if (low === 'full') return 'Full';
  return '';
}

function buildPreservedSummaryItems(preserved: Record<string, unknown>): string[] {
  if (!preserved.has_preserved) return [];
  const items: string[] = [];
  if (Number(preserved.servers ?? 0) > 0) {
    items.push(`${tr('серверы', 'servers')}: ${Number(preserved.servers)}`);
  }
  if (Number(preserved.profiles ?? 0) > 0) {
    items.push(`${tr('профили', 'profiles')}: ${Number(preserved.profiles)}`);
  }
  if (Number(preserved.schedules ?? 0) > 0) {
    items.push(`${tr('расписания', 'schedules')}: ${Number(preserved.schedules)}`);
  }
  if (preserved.guest_mode_enabled) {
    items.push(tr('гостевой режим', 'guest mode'));
  }
  if (preserved.telegram_enabled) {
    items.push('Telegram');
  }
  if (Number(preserved.hosts_lists ?? 0) > 0) {
    items.push(`${tr('списки hosts', 'hosts lists')}: ${Number(preserved.hosts_lists)}`);
  }
  if (Number(preserved.warp_auto_sources ?? 0) > 0) {
    items.push(`${tr('источники WARP Auto', 'WARP Auto sources')}: ${Number(preserved.warp_auto_sources)}`);
  }
  return items;
}

function isSafeRepoUrl(repo: string): string {
  const clean = repo.trim().replace(/^https?:\/\/github\.com\//i, '').replace(/\/+$/, '');
  return clean ? `https://github.com/${clean}` : '';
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
  const activeProgressModalIdRef = useRef<string>('');
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [editionBusy, setEditionBusy] = useState(false);
  const [editionMeta, setEditionMeta] = useState<Record<string, unknown> | null>(null);
  const [safeUpdate, setSafeUpdate] = useState<SafeUpdateState | null>(null);
  const [components, setComponents] = useState<ComponentInfo[]>([
    {
      id: 'tachyon',
      title: 'Tachyon',
      subtitleRu: MANAGED_DEFS[0].subtitleRu,
      subtitleEn: MANAGED_DEFS[0].subtitleEn,
      currentVersion: String(sysInfo.tachyon_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_latest_version ?? ''),
      status: 'unknown',
      installed: true,
      repo: MANAGED_DEFS[0].defaultRepo,
      backupVersion: String(sysInfo.tachyon_backup_version ?? ''),
      canRollback: Boolean(sysInfo.tachyon_backup_version),
      currentSha: String(sysInfo.tachyon_commit_sha ?? ''),
      latestSha: '',
      compareUrl: '',
      compareCommits: [],
      compareTotalCommits: 0,
      edition: edition === 'light' ? 'light' : 'full',
      prerelease: false,
      releaseNotes: '',
      releaseUrl: '',
    },
    {
      id: 'tachyon-core',
      title: 'Tachyon Core',
      subtitleRu: MANAGED_DEFS[1].subtitleRu,
      subtitleEn: MANAGED_DEFS[1].subtitleEn,
      currentVersion: String(sysInfo.tachyon_core_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_core_latest_version ?? ''),
      status: 'unknown',
      installed: !isNotInstalledVersion(String(sysInfo.tachyon_core_version ?? '')),
      repo: MANAGED_DEFS[1].defaultRepo,
      backupVersion: String(sysInfo.tachyon_core_backup_version ?? ''),
      canRollback: Boolean(sysInfo.tachyon_core_backup_version),
      currentSha: '',
      latestSha: '',
      compareUrl: '',
      compareCommits: [],
      compareTotalCommits: 0,
      edition: String((statusInfo as Record<string, unknown>).core_edition ?? sysInfo.core_edition ?? ''),
      prerelease: false,
      releaseNotes: '',
      releaseUrl: '',
    },
  ]);

  const applyCheckData = useCallback(
    (resp: Record<string, unknown>) => {
      const compList = Array.isArray(resp.components)
        ? (resp.components as Array<Record<string, unknown>>)
        : [];
      const resultList = Array.isArray(resp.results)
        ? (resp.results as Array<Record<string, unknown>>)
        : [];
      const findEntry = (id: 'tachyon' | 'tachyon-core') =>
        compList.find((c) => c && (c.id === id || c.component === id)) ??
        resultList.find((r) => r && r.component === id);

      const next: ComponentInfo[] = MANAGED_DEFS.map((def) => {
        const entry = findEntry(def.id);
        const fallbackVer =
          def.id === 'tachyon'
            ? (resp.orchestrator_version ?? sysInfo.tachyon_version)
            : (resp.core_installed ?? sysInfo.tachyon_core_version);
        const fallbackLatest =
          def.id === 'tachyon'
            ? resp.orchestrator_latest
            : resp.core_latest;
        const currentVersion = String(entry?.version ?? entry?.current_version ?? fallbackVer ?? '—').trim() || '—';
        const installed =
          entry?.installed !== undefined
            ? Boolean(entry.installed)
            : def.id === 'tachyon'
              ? true
              : !isNotInstalledVersion(currentVersion);
        const latestVersion = String(entry?.latest ?? entry?.latest_version ?? fallbackLatest ?? '').trim();
        const rawStatus = String(entry?.status ?? '').trim();
        const currentSha = String(entry?.current_sha ?? (def.id === 'tachyon' ? sysInfo.tachyon_commit_sha ?? '' : '')).trim();
        const latestSha = String(entry?.latest_sha ?? '').trim();
        const status = rawStatus
          ? rawStatus
          : !installed
            ? 'not_installed'
            : latestVersion && currentVersion !== '—' && latestVersion !== currentVersion
              ? 'outdated'
              : currentSha && latestSha && formatShortSha(currentSha) !== formatShortSha(latestSha)
                ? 'outdated_same_release'
                : latestVersion && currentVersion === latestVersion
                  ? 'latest'
                  : 'unknown';
        const backupVersion = String(
          entry?.backup_version ??
            (def.id === 'tachyon'
              ? sysInfo.tachyon_backup_version ?? ''
              : sysInfo.tachyon_core_backup_version ?? ''),
        ).trim();
        const canRollback =
          entry?.can_rollback !== undefined
            ? Boolean(entry.can_rollback) && Boolean(backupVersion) && backupVersion !== currentVersion
            : installed && Boolean(backupVersion) && backupVersion !== currentVersion;
        const prerelease =
          Boolean(entry?.prerelease) || /-(beta|rc|alpha)/i.test(latestVersion);
        const compEdition = String(
          entry?.edition ??
            (def.id === 'tachyon'
              ? edition
              : (statusInfo as Record<string, unknown>).core_edition ?? sysInfo.core_edition ?? ''),
        ).trim();

        const repo = String(entry?.repo ?? def.defaultRepo);
        const compareCommits = normalizeCompareCommits(entry?.compare_commits);
        const compareTotalCommits =
          Number(entry?.compare_total_commits ?? compareCommits.length) || compareCommits.length;
        const compareUrl =
          status === 'outdated_same_release'
            ? buildCompareUrl(repo, currentSha, latestSha, String(entry?.compare_url ?? ''))
            : '';

        return {
          id: def.id,
          title: def.title,
          subtitleRu: def.subtitleRu,
          subtitleEn: def.subtitleEn,
          currentVersion,
          latestVersion,
          status,
          installed,
          repo,
          backupVersion,
          canRollback,
          currentSha,
          latestSha,
          compareUrl,
          compareCommits,
          compareTotalCommits,
          edition: compEdition,
          prerelease,
          releaseNotes: String(entry?.release_notes ?? entry?.body ?? ''),
          releaseUrl: String(entry?.release_url ?? ''),
        };
      });

      setComponents(next);
    },
    [edition, statusInfo, sysInfo],
  );

  const loadCachedUpdates = useCallback(async () => {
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
    }
  }, [applyCheckData]);

  const pollCheckJob = useCallback(async (jobId: string) => {
    for (let i = 0; i < 20; i++) {
      const st = await endpoints.components.jobStatus(jobId);
      const statusStr = String(st.status ?? '').toLowerCase();
      if (
        st.completed === true ||
        st.running === false ||
        statusStr === 'completed' ||
        statusStr === 'done' ||
        statusStr === 'failed' ||
        statusStr === 'error'
      ) {
        return;
      }
      await new Promise((resolve) => window.setTimeout(resolve, 600));
    }
  }, []);

  const checkUpdates = useCallback(
    async (triggerLiveJobs = false) => {
      setChecking(true);
      try {
        if (triggerLiveJobs) {
          const started = await Promise.allSettled([
            endpoints.components.action({ component: 'tachyon', action: 'check_update' }),
            endpoints.components.action({ component: 'tachyon-core', action: 'check_update' }),
          ]);
          const jobIds: string[] = [];
          for (const res of started) {
            if (res.status === 'fulfilled') {
              const id = typeof res.value.job_id === 'string' ? res.value.job_id : '';
              if (id.startsWith('comp-')) jobIds.push(id);
            }
          }
          if (jobIds.length > 0) {
            await Promise.allSettled(jobIds.map((id) => pollCheckJob(id)));
          }
        }
        await loadCachedUpdates();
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
    },
    [loadCachedUpdates, pollCheckJob],
  );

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
        preflightReady: preflight ? preflight.ready !== false : true,
        preflightErrors: errors,
        preflightWarnings: warnings,
        state: (st.state as SafeUpdateState['state']) ?? null,
      });
    } catch {
      setSafeUpdate(null);
    }
  }, []);

  useEffect(() => {
    void checkUpdates(false);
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
      await endpoints.components.action({
        component: 'tachyon',
        action: 'set_update_channel',
        variant: nextChannel,
      });
    } catch {
      try {
        await endpoints.config.saveSettings({ component_update_channel: nextChannel });
      } catch {
        // Keep local draft value updated if offline.
      }
    }
    void checkUpdates(true);
  };

  const runAction = async (
    comp: ComponentInfo,
    action: 'install' | 'update' | 'check_update' | 'reinstall' | 'rollback',
    opts?: { waitForCompletion?: boolean },
  ): Promise<boolean> => {
    if (action === 'install') {
      const confirmed = await confirmDialog({
        title: tr('Установить {title}?', 'Install {title}?').replace('{title}', comp.title),
        message: tr(
          'Пакет будет загружен и установлен на устройство.',
          'The package will be downloaded and installed on the device.',
        ),
        confirmLabel: tr('Установить', 'Install'),
      });
      if (!confirmed) return false;
    } else if (action === 'reinstall') {
      const confirmed = await confirmDialog({
        title: tr('Переустановить {title}?', 'Reinstall {title}?').replace('{title}', comp.title),
        message: tr(
          'Пакет будет загружен и установлен повторно поверх текущей версии.',
          'The package will be downloaded and reinstalled over the current version.',
        ),
        confirmLabel: tr('Переустановить', 'Reinstall'),
      });
      if (!confirmed) return false;
    } else if (action === 'rollback') {
      const confirmed = await confirmDialog({
        title: tr('Откатить {title}?', 'Rollback {title}?').replace('{title}', comp.title),
        message: comp.backupVersion
          ? tr(
              'Восстановить резервную версию {ver}? Служба будет перезапущена.',
              'Restore backup version {ver}? The service will restart.',
            ).replace('{ver}', comp.backupVersion)
          : tr(
              'Восстановить предыдущую версию компонента?',
              'Restore the previous component version?',
            ),
        confirmLabel: tr('Откатить', 'Rollback'),
        danger: true,
      });
      if (!confirmed) return false;
    }
    setBusyComp(comp.id);
    try {
      const resp = await endpoints.components.action({
        component: comp.id,
        action,
      });
      const outerResult =
        resp.result && typeof resp.result === 'object'
          ? (resp.result as Record<string, unknown>)
          : null;
      const innerResult =
        outerResult?.result && typeof outerResult.result === 'object'
          ? (outerResult.result as Record<string, unknown>)
          : null;
      const unwrappedResult: Record<string, unknown> | null = outerResult
        ? {
            ...outerResult,
            ok: outerResult.ok ?? innerResult?.ok ?? resp.ok !== false,
            message:
              outerResult.message ??
              innerResult?.message ??
              outerResult.error ??
              innerResult?.error ??
              resp.message,
            error: outerResult.error ?? innerResult?.error ?? resp.error,
          }
        : null;
      const initialMessage = String(
        unwrappedResult?.message ?? resp.message ?? resp.error ?? '',
      );

      let completedOk = true;
      let settled = false;
      let resolveWait: (ok: boolean) => void = () => undefined;
      const settle = (ok: boolean) => {
        if (settled) return;
        settled = true;
        completedOk = ok;
        resolveWait(ok);
      };
      const waitPromise = opts?.waitForCompletion
        ? new Promise<boolean>((resolve) => {
            resolveWait = resolve;
          })
        : null;

      if (activeProgressModalIdRef.current) {
        closeModal(activeProgressModalIdRef.current);
        activeProgressModalIdRef.current = '';
      }

      const sameReleaseBuild = comp.status === 'outdated_same_release';
      const compareUrl = sameReleaseBuild
        ? comp.compareUrl || buildCompareUrl(comp.repo, comp.currentSha, comp.latestSha)
        : '';

      activeProgressModalIdRef.current = openUpdateProgressModal({
        component: comp.id,
        componentTitle: comp.title,
        action,
        jobId: typeof resp.job_id === 'string' ? resp.job_id : undefined,
        useComponentJobStatus: action === 'check_update' ? true : undefined,
        currentVersion: comp.installed ? comp.currentVersion : undefined,
        targetVersion: action === 'update' || action === 'install' ? comp.latestVersion || undefined : undefined,
        currentSha: comp.currentSha || undefined,
        targetSha: action === 'update' || action === 'install' ? comp.latestSha || undefined : undefined,
        expectedVersion: (action === 'update' || action === 'install') && comp.id === 'tachyon' ? comp.latestVersion || undefined : undefined,
        expectedSha: (action === 'update' || action === 'install') && comp.id === 'tachyon' ? comp.latestSha || undefined : undefined,
        repo: comp.repo || undefined,
        compareUrl: compareUrl || undefined,
        releaseUrl: comp.releaseUrl || undefined,
        reloadOnComplete: comp.id === 'tachyon' && action !== 'check_update',
        result: unwrappedResult,
        initialMessage,
        onInstall:
          action === 'check_update'
            ? () => void runAction(comp, comp.installed ? 'update' : 'install')
            : undefined,
        onComplete: (ok) => {
          void loadCachedUpdates();
          void refreshSafeUpdate();
          settle(ok);
        },
      });
      await refreshSafeUpdate();
      if (unwrappedResult) {
        settle(unwrappedResult.ok !== false);
      } else if (waitPromise) {
        completedOk = await waitPromise;
      }
      return completedOk;
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Ошибка запуска обновления', 'Failed to start update'),
        'error',
      );
      return false;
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
        componentTitle: comp.title,
        action: `install ${tag}`,
        jobId: typeof resp.job_id === 'string' ? resp.job_id : undefined,
        useComponentJobStatus: true,
        currentVersion: comp.installed ? comp.currentVersion : undefined,
        targetVersion: tag,
        currentSha: comp.currentSha || undefined,
        expectedVersion: comp.id === 'tachyon' ? tag : undefined,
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
    // Always upgrade tachyon-core before tachyon, since upgrading tachyon restarts the daemon.
    const outdatedList = components
      .filter((c) => isOutdatedStatus(c.status))
      .sort((a, b) => (a.id === 'tachyon-core' ? -1 : b.id === 'tachyon-core' ? 1 : 0));
    if (outdatedList.length === 0) return;
    for (const comp of outdatedList) {
      const ok = await runAction(comp, 'update', { waitForCompletion: true });
      if (!ok) break;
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
                componentTitle: `Tachyon (${target === 'light' ? 'Light' : 'Full'})`,
                action: 'reinstall',
                jobId: typeof res.job_id === 'string' ? res.job_id : undefined,
                useComponentJobStatus: true,
                expectedEdition: target,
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

  const openCompNotes = (comp: ComponentInfo, withCompare = false) =>
    openReleaseNotesModal({
      component: comp.id,
      title: comp.title,
      tag: comp.latestVersion || comp.currentVersion,
      body: comp.releaseNotes,
      releaseUrl: comp.releaseUrl,
      ...(withCompare
        ? {
            repo: comp.repo,
            currentSha: comp.currentSha,
            latestSha: comp.latestSha,
            compareUrl: comp.compareUrl || buildCompareUrl(comp.repo, comp.currentSha, comp.latestSha),
            compareCommits: comp.compareCommits,
            compareTotalCommits: comp.compareTotalCommits,
          }
        : {}),
    });

  const handleSafeRollback = async () => {
    const ok = await confirmDialog({
      title: tr('Откатить обновление?', 'Rollback update?'),
      message: tr(
        'Будет восстановлена предыдущая версия компонента.',
        'The previous component version will be restored.',
      ),
      confirmLabel: tr('Откатить сейчас', 'Rollback now'),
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

  const outdatedCount = components.filter((c) => isOutdatedStatus(c.status)).length;
  const coreEdition = (
    String((statusInfo as Record<string, unknown>).core_edition ?? '').trim() ||
    String(editionMeta?.current_core_edition ?? '').trim() ||
    String(sysInfo.core_edition ?? '').trim()
  ).toLowerCase();
  const coreEditionLabel = coreEdition === 'light' ? 'Light' : coreEdition === 'full' ? 'Full' : coreEdition || tr('неизвестно', 'unknown');
  const normalizedPanelEdition = edition === 'light' ? 'light' : 'full';
  const coreMismatch = Boolean(
    sysInfo.core_edition_mismatch ||
      (coreEdition && coreEdition !== 'unknown' && coreEdition !== normalizedPanelEdition),
  );
  const rawPreserved = editionMeta?.preserved_full_config ?? sysInfo.preserved_full_config;
  const preservedItems =
    edition === 'light' && rawPreserved && typeof rawPreserved === 'object'
      ? buildPreservedSummaryItems(rawPreserved as Record<string, unknown>)
      : [];

  const summaryPill = checking
    ? tr('Проверка…', 'Checking…')
    : outdatedCount > 0
      ? tr('Доступно обновление', 'Update available')
      : tr('Всё актуально', 'All up to date');
  const summaryDotClass = checking
    ? 'tachyon_updates-status-dot--neutral'
    : outdatedCount > 0
      ? 'tachyon_updates-status-dot--update'
      : 'tachyon_updates-status-dot--ok';

  return (
    <div id="updates-status" class="tachyon_updates-page" data-screen="updates">
      {/* 1. Safe Update Panel */}
      <section id="tachyon-safe-update-panel" class="tachyon_updates-panel">
        {safeUpdate?.pending && (
          <div class="tachyon_updates-safe-banner" data-safe-update-banner>
            <div class="tachyon_updates-safe-banner__info">
              <strong>
                {tr('Ожидается подтверждение обновления', 'Update confirmation pending')}
              </strong>
              <span class="tachyon_updates-safe-banner__meta">
                {safeUpdate.state?.component ?? 'tachyon-core'}:{' '}
                {safeUpdate.state?.previous_version ?? '—'} →{' '}
                {safeUpdate.state?.target_version ?? '—'} ·{' '}
                {tr('осталось', 'remaining')}: {formatCountdown(safeUpdate.remaining_secs)}
              </span>
            </div>
            <div class="tachyon_updates-safe-banner__actions">
              <button type="button" class="btn btn-sm btn-primary" onClick={() => void handleSafeConfirm()}>
                {tr('Подтвердить обновление', 'Confirm update')}
              </button>
              <button type="button" class="btn btn-sm btn-danger" onClick={() => void handleSafeRollback()}>
                {tr('Откатить сейчас', 'Rollback now')}
              </button>
            </div>
          </div>
        )}
        <div class="tachyon_updates-safe-settings" data-safe-update-settings>
          <div class="tachyon_updates-safe-settings__row">
            <label>
              <Switch
                data-safe-update-toggle
                checked={Boolean(safeUpdate?.safe_update_enabled)}
                onChange={(checked) =>
                  void persistSafeUpdateSetting({ safe_update_enabled: checked })
                }
              />
              {tr('Безопасное обновление (commit-confirm)', 'Safe update (commit-confirm)')}
            </label>
            <label>
              <span class="ty-muted">{tr('Окно подтверждения', 'Confirmation window')}</span>
              <select
                class="ty-select tachyon_updates-channel-select"
                data-safe-update-window
                style={{ width: 'auto' }}
                value={String(safeUpdate?.safe_update_confirm_mins ?? 10)}
                onChange={(e) =>
                  void persistSafeUpdateSetting({
                    safe_update_confirm_mins: normalizeConfirmMins(
                      (e.currentTarget as HTMLSelectElement).value,
                    ),
                  })
                }
              >
                <option value="5">5 {tr('мин', 'min')}</option>
                <option value="10">10 {tr('мин', 'min')}</option>
                <option value="15">15 {tr('мин', 'min')}</option>
              </select>
            </label>
          </div>
          {safeUpdate?.safe_update_enabled && !safeUpdate.preflightReady && (
            <div class="tachyon_updates-safe-settings__warn" role="alert" data-safe-update-errors>
              {safeUpdate.preflightErrors.join('; ') ||
                tr('Откат не готов к безопасному обновлению', 'Rollback prerequisites are not met')}
            </div>
          )}
          {safeUpdate?.safe_update_enabled &&
            safeUpdate.preflightWarnings &&
            safeUpdate.preflightWarnings.length > 0 && (
              <div class="tachyon-ipv6-warning-banner" role="status" data-safe-update-warnings>
                {safeUpdate.preflightWarnings.join(' · ')}
              </div>
            )}
        </div>
      </section>

      {/* 2. Unified Components List Panel */}
      <section class="tachyon_updates-panel">
        <div class="tachyon_updates-panel__header">
          <div class="tachyon_updates-panel__header-left">
            <h3 class="tachyon_updates-panel__title">
              {tr('Компоненты и ядро', 'Components & Core')}
            </h3>
            <span
              class={`tachyon_updates-summary-pill${outdatedCount > 0 ? ' tachyon_updates-summary-pill--update' : checking ? '' : ' tachyon_updates-summary-pill--ok'}`}
              data-updates-summary-pill
            >
              <span class={`tachyon_updates-status-dot ${summaryDotClass}`} />
              <span>{summaryPill}</span>
            </span>
          </div>
          <div class="tachyon_updates-panel__header-actions">
            <select
              id="ty-updates-channel"
              class="ty-select tachyon_updates-channel-select"
              style={{ width: 'auto' }}
              aria-label={tr('Канал обновлений', 'Update channel')}
              value={channel}
              onChange={(e) =>
                void handleChannelChange((e.currentTarget as HTMLSelectElement).value)
              }
            >
              <option value="auto">{tr('Канал: Авто', 'Channel: Auto')}</option>
              <option value="stable">{tr('Канал: Стабильные', 'Channel: Stable')}</option>
              <option value="beta">{tr('Канал: Beta и RC', 'Channel: Beta & RC')}</option>
            </select>
            {outdatedCount >= 2 && (
              <button
                type="button"
                class="btn btn-sm btn-primary tachyon_updates-panel__btn"
                disabled={busyComp !== null}
                onClick={() => void handleUpdateAll()}
              >
                {tr('Обновить всё', 'Update all')}
              </button>
            )}
            <button
              type="button"
              class="btn btn-sm btn-primary tachyon_updates-panel__btn"
              disabled={checking}
              onClick={() => void checkUpdates(true)}
            >
              {checking
                ? tr('Проверка…', 'Checking…')
                : tr('Проверить обновления', 'Check updates')}
            </button>
          </div>
        </div>

        <div id="tachyon_updates-components" class="tachyon_updates-list">
          {components.map((comp) => {
            const outdated = isOutdatedStatus(comp.status);
            const sameRelease = comp.status === 'outdated_same_release';
            const rowCompareUrl = sameRelease
              ? comp.compareUrl || buildCompareUrl(comp.repo, comp.currentSha, comp.latestSha)
              : '';
            const changesCount = comp.compareTotalCommits || comp.compareCommits.length;
            const isDevNewer = comp.status === 'newer_than_release' || comp.status === 'dev';
            const edBadge = formatEditionBadge(comp.edition);
            const shortCurSha = formatShortSha(comp.currentSha);
            const shortLatestSha = formatShortSha(comp.latestSha);
            const versionChip = comp.installed
              ? shortCurSha
                ? `${comp.currentVersion} (${shortCurSha})`
                : comp.currentVersion
              : tr('Не установлен', 'Not installed');
            const repoUrl = isSafeRepoUrl(comp.repo);
            const showPrimaryInstall = !comp.installed || outdated;
            const statusDotClass = !comp.installed
              ? 'tachyon_updates-status-dot--warn'
              : outdated
                ? 'tachyon_updates-status-dot--update'
                : comp.status === 'latest'
                  ? 'tachyon_updates-status-dot--ok'
                  : 'tachyon_updates-status-dot--neutral';

            return (
              <div key={comp.id} class="tachyon_updates-row" data-component-card={comp.id}>
                {/* Col 1: Identity */}
                <div class="tachyon_updates-row__identity">
                  <div class="tachyon_updates-row__title-line">
                    <span class="tachyon_updates-row__name">{comp.title}</span>
                    <span class="tachyon_updates-row__version">
                      {versionChip}
                    </span>
                    {edBadge && (
                      <span class={`tachyon-edition-badge${comp.edition === 'light' ? ' tachyon-edition-badge--light' : ''}`}>
                        {edBadge}
                      </span>
                    )}
                  </div>
                  <div class="tachyon_updates-row__subtitle">
                    {tr(comp.subtitleRu, comp.subtitleEn)}
                  </div>
                </div>

                {/* Col 2: Status */}
                <div class="tachyon_updates-row__status">
                  <span class={`tachyon_updates-status-dot ${statusDotClass}`} />
                  {!comp.installed ? (
                    <span class="tachyon_updates-row__status-text">
                      {tr('Не установлен', 'Not installed')}
                    </span>
                  ) : sameRelease ? (
                    <>
                      <span class="tachyon_updates-row__status-text">
                        {tr('Новая сборка', 'New build')}{' '}
                        {rowCompareUrl ? (
                          <a
                            href={rowCompareUrl}
                            target="_blank"
                            rel="noopener noreferrer"
                            class="tachyon_updates-row__status-link mono ty-tabnum"
                            data-compare-link={comp.id}
                            title={tr('Сравнить на GitHub', 'Compare on GitHub')}
                          >
                            {shortCurSha || '—'} → {shortLatestSha || '—'}
                          </a>
                        ) : (
                          <span class="mono ty-tabnum">
                            {shortCurSha || '—'} → {shortLatestSha || '—'}
                          </span>
                        )}
                      </span>
                      <button
                        type="button"
                        class="ty-cmp-btn"
                        data-same-release-changes-btn={comp.id}
                        onClick={() => openCompNotes(comp, true)}
                      >
                        {changesCount > 0 ? `${tr('Изменения', 'Changes')} (${changesCount})` : tr('Изменения', 'Changes')}
                      </button>
                    </>
                  ) : outdated && comp.latestVersion ? (
                    <>
                      <span class="tachyon_updates-row__status-text">
                        {tr('Доступна', 'Available')}{' '}
                        <button
                          type="button"
                          class="tachyon_updates-row__status-link"
                          style={{ background: 'transparent', border: 'none', padding: 0, cursor: 'pointer' }}
                          onClick={() =>
                            openReleaseNotesModal({
                              title: comp.title,
                              tag: comp.latestVersion,
                              body: comp.releaseNotes,
                              releaseUrl: comp.releaseUrl,
                            })
                          }
                        >
                          {comp.latestVersion}
                        </button>
                      </span>
                      {comp.prerelease && (
                        <span class="tachyon-prerelease-pill">
                          {comp.latestVersion.toLowerCase().includes('rc') ? 'RC' : 'Beta'}
                        </span>
                      )}
                    </>
                  ) : isDevNewer && comp.latestVersion ? (
                    <span class="tachyon_updates-row__status-text">
                      {tr('Новее релиза', 'Newer than release')}{' '}
                      <button
                        type="button"
                        class="tachyon_updates-row__status-link"
                        style={{ background: 'transparent', border: 'none', padding: 0, cursor: 'pointer' }}
                        onClick={() =>
                          openReleaseNotesModal({
                            title: comp.title,
                            tag: comp.latestVersion,
                            body: comp.releaseNotes,
                            releaseUrl: comp.releaseUrl,
                          })
                        }
                      >
                        {comp.latestVersion}
                      </button>
                    </span>
                  ) : (
                    <span class="tachyon_updates-row__status-text">
                      {comp.status === 'latest'
                        ? tr('Актуально', 'Up to date')
                        : tr('Не проверялось', 'Not checked')}
                    </span>
                  )}
                </div>

                {/* Col 3: Actions */}
                <div class="tachyon_updates-row__actions">
                  {showPrimaryInstall && (
                    <button
                      type="button"
                      class="btn btn-sm btn-primary tachyon_updates-row__btn"
                      data-install-btn={comp.id}
                      disabled={busyComp === comp.id}
                      onClick={() => void runAction(comp, comp.installed ? 'update' : 'install')}
                    >
                      {!comp.installed ? tr('Установить', 'Install') : tr('Обновить', 'Update')}
                    </button>
                  )}
                  <button
                    type="button"
                    class="btn btn-sm tachyon_updates-row__btn"
                    data-versions-btn={comp.id}
                    disabled={busyComp === comp.id}
                    onClick={() =>
                      openVersionPickerModal({
                        component: comp.id,
                        title: comp.title,
                        currentVersion: comp.currentVersion,
                        channel,
                        onChannelChange: (nextCh) => {
                          draftStore.setField('settings', 'component_update_channel', nextCh);
                          void checkUpdates(true);
                        },
                        onInstall: (tag, url) => void handleInstallVersion(comp, tag, url),
                      })
                    }
                  >
                    {tr('Версии', 'Versions')}
                  </button>
                  <div class="tachyon_updates-menu-wrap">
                    <button
                      type="button"
                      class={`tachyon_updates-menu-trigger${openMenuId === comp.id ? ' is-open' : ''}`}
                      aria-label={tr('Дополнительные действия', 'More actions')}
                      onClick={(e) => {
                        e.stopPropagation();
                        setOpenMenuId((prev) => (prev === comp.id ? null : comp.id));
                      }}
                    >
                      ⋯
                    </button>
                    {openMenuId === comp.id && (
                      <div class="tachyon_updates-menu" role="menu">
                        <button
                          type="button"
                          class="tachyon_updates-menu__item"
                          onClick={() => openCompNotes(comp, sameRelease)}
                        >
                          {tr('Что нового', "What's new")}
                        </button>
                        {comp.installed && (
                          <button
                            type="button"
                            class="tachyon_updates-menu__item"
                            onClick={() => void runAction(comp, 'check_update')}
                          >
                            {tr('Проверить обновление', 'Check update')}
                          </button>
                        )}
                        {comp.installed && (
                          <button
                            type="button"
                            class="tachyon_updates-menu__item"
                            onClick={() => void runAction(comp, 'reinstall')}
                          >
                            {tr('Переустановить', 'Reinstall')}
                          </button>
                        )}
                        {comp.canRollback && (
                          <button
                            type="button"
                            class="tachyon_updates-menu__item"
                            onClick={() => void runAction(comp, 'rollback')}
                          >
                            {tr('Откатить ({ver})', 'Rollback ({ver})').replace('{ver}', comp.backupVersion)}
                          </button>
                        )}
                        <div class="tachyon_updates-menu__divider" role="separator" />
                        <button
                          type="button"
                          class="tachyon_updates-menu__item"
                          onClick={() =>
                            void copyToClipboard(
                              `${comp.title} ${comp.currentVersion}`.trim(),
                              'Версия скопирована',
                              'Version copied',
                            )
                          }
                        >
                          {tr('Скопировать версию', 'Copy version')}
                        </button>
                        {repoUrl && (
                          <a
                            href={repoUrl}
                            target="_blank"
                            rel="noopener noreferrer"
                            class="tachyon_updates-menu__item"
                            role="menuitem"
                          >
                            {tr('Открыть на GitHub', 'Open on GitHub')}
                          </a>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* 3. Build Edition Bar (verbatim beta.8) */}
      <section
        id="tachyon_updates-edition-card"
        class="tachyon_updates-edition-bar"
        data-edition-card
      >
        <div class="tachyon-edition-bar__main">
          <div class="tachyon-edition-bar__left">
            <span class="tachyon-edition-bar__label">
              {tr('Редакция', 'Edition')}
            </span>
            <div class="tachyon-mode-switcher" role="group" aria-label={tr('Редакция сборки', 'Build edition')}>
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
            <span class="tachyon-edition-bar__desc">
              {edition === 'light'
                ? tr(
                    'Light (меньше RAM/Flash): маршруты, подписки, балансировщики, Desync. Без серверов, профилей и Telegram-бота (настройки сохраняются).',
                    'Light (lower RAM/Flash): routing, subscriptions, balancers, Desync. No servers, profiles, or Telegram bot (settings preserved).',
                  )
                : tr(
                    'Full (от 10 МБ Flash): все функции Light, входящие серверы, профили, расписания, Telegram-бот и расширенная диагностика.',
                    'Full (10+ MB Flash): everything in Light plus inbound servers, profiles, schedules, Telegram bot, and full diagnostics.',
                  )}
            </span>
          </div>
          {coreMismatch && (
            <span class="tachyon-edition-badge tachyon-edition-badge--warn">
              {tr('Ядро', 'Core')}: {coreEditionLabel}
            </span>
          )}
        </div>

        {coreMismatch && (
          <div class="tachyon-edition-banner tachyon-edition-banner--warn">
            <div class="tachyon-edition-banner__text">
              {tr(
                'Активны входящие серверы, но ядро Light. Переключите tachyon-core на Full.',
                'Inbound servers are active with Light core. Switch tachyon-core to Full.',
              )}
            </div>
            <button
              type="button"
              class="btn btn-sm"
              disabled={editionBusy}
              onClick={() => void handleRequestEditionSwitch('full', true)}
            >
              {tr('Переключить ядро на Full', 'Switch core to Full')}
            </button>
          </div>
        )}

        {preservedItems.length > 0 && (
          <div class="tachyon-edition-banner tachyon-edition-banner--info">
            <div class="tachyon-edition-banner__text">
              {tr(
                `Настройки полной редакции сохранены (${preservedItems.join(', ')}) и автоматически восстановятся при переходе на Full.`,
                `Full-edition configuration is preserved (${preservedItems.join(', ')}) and will restore automatically when switching back to Full.`,
              )}
            </div>
          </div>
        )}
      </section>
    </div>
  );
}
