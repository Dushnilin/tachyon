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

interface ComponentInfo {
  id: 'tachyon' | 'tachyon-core';
  title: string;
  currentVersion: string;
  latestVersion: string;
  status: string;
}

interface SafeUpdateState {
  pending: boolean;
  remaining_secs: number;
  safe_update_enabled?: boolean;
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

export default function UpdatesView(_props: ScreenProps) {
  useLang();
  useDraft();
  const edition = useAppSelector((s) => s.edition);
  const sysInfo = useAppSelector((s) => s.bootstrap?.system ?? {});
  const channel = String(
    draftStore.getField('settings', 'component_update_channel') ?? 'auto',
  );

  const [checking, setChecking] = useState(false);
  const [busyComp, setBusyComp] = useState<string | null>(null);
  const [safeUpdate, setSafeUpdate] = useState<SafeUpdateState | null>(null);
  const [components, setComponents] = useState<ComponentInfo[]>([
    {
      id: 'tachyon',
      title: 'Tachyon',
      currentVersion: String(sysInfo.tachyon_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_latest_version ?? ''),
      status: 'unknown',
    },
    {
      id: 'tachyon-core',
      title: 'Tachyon Core',
      currentVersion: String(sysInfo.tachyon_core_version ?? '—'),
      latestVersion: String(sysInfo.tachyon_core_latest_version ?? ''),
      status: 'unknown',
    },
  ]);

  const applyCheckData = useCallback((resp: Record<string, unknown>) => {
    const compList = Array.isArray(resp.components)
      ? (resp.components as Array<Record<string, unknown>>)
      : [];
    const findComp = (id: 'tachyon' | 'tachyon-core') =>
      compList.find((c) => c && c.id === id);

    const parseEntry = (
      id: 'tachyon' | 'tachyon-core',
      title: string,
      fallbackVer: unknown,
      fallbackLatest: unknown,
    ): ComponentInfo => {
      const entry = findComp(id);
      const currentVersion = String(
        entry?.version ?? fallbackVer ?? '—',
      ).trim() || '—';
      const latestVersion = String(
        entry?.latest ?? fallbackLatest ?? '',
      ).trim();
      const status =
        latestVersion && currentVersion !== '—' && latestVersion !== currentVersion
          ? 'outdated'
          : latestVersion && currentVersion === latestVersion
            ? 'latest'
            : 'unknown';
      return {
        id,
        title: String(entry?.name ?? title),
        currentVersion,
        latestVersion,
        status,
      };
    };

    setComponents([
      parseEntry(
        'tachyon',
        'Tachyon',
        resp.orchestrator_version,
        resp.orchestrator_latest,
      ),
      parseEntry(
        'tachyon-core',
        'Tachyon Core',
        resp.core_installed,
        resp.core_latest,
      ),
    ]);
  }, []);

  const checkUpdates = useCallback(async () => {
    setChecking(true);
    try {
      const resp = await endpoints.updates.check();
      applyCheckData(resp);
    } catch (err) {
      showToast(err instanceof Error
            ? err.message
            : tr('Ошибка проверки обновлений', 'Update check failed'), 'error');
    } finally {
      setChecking(false);
    }
  }, [applyCheckData]);

  const refreshSafeUpdate = useCallback(async () => {
    try {
      const st = await endpoints.updates.safeUpdateStatus();
      setSafeUpdate({
        pending: Boolean(st.pending),
        remaining_secs: Number(st.remaining_secs ?? 0),
        safe_update_enabled: Boolean(st.safe_update_enabled),
        state: (st.state as SafeUpdateState['state']) ?? null,
      });
    } catch {
      setSafeUpdate(null);
    }
  }, []);

  useEffect(() => {
    void checkUpdates();
    void refreshSafeUpdate();
  }, [checkUpdates, refreshSafeUpdate]);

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
        result: resultObj,
        initialMessage: String(resultObj?.message ?? resp.message ?? ''),
      });
      await refreshSafeUpdate();
    } catch (err) {
      showToast(err instanceof Error
            ? err.message
            : tr('Ошибка запуска обновления', 'Failed to start update'), 'error');
    } finally {
      setBusyComp(null);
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

  return (
    <section class="card ty-stack" data-screen="updates">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
        <div>
          <div class="card-title" style={{ marginBottom: '4px' }}>
            {tr('Компоненты и ядро', 'Components & Core')}
          </div>
          <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
            {tr(
              'Проверка версий, безопасное обновление с подтверждением и переключение редакций.',
              'Version checks, safe update confirmation, and edition details.',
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
              draftStore.setField(
                'settings',
                'component_update_channel',
                (e.currentTarget as HTMLSelectElement).value,
              )
            }
          >
            <option value="auto">{tr('Авто', 'Auto')}</option>
            <option value="stable">{tr('Stable', 'Stable')}</option>
            <option value="beta">{tr('Beta / RC', 'Beta / RC')}</option>
          </select>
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

      <div class="tachyon_updates-page__component" data-edition-card>
        <div class="tachyon_updates-page__component__header">
          <span class="tachyon_updates-page__component__title">
            {tr('Редакция сборки', 'Build Edition')}
          </span>
          <span class="tachyon_updates-page__component__header-version">
            {edition === 'light' ? 'Light' : 'Full'}
          </span>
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
      </div>

      <div class="tachyon_updates-page__components">
        {components.map((comp) => {
          const outdated =
            comp.status === 'outdated' || comp.status === 'outdated_same_release';
          return (
            <div key={comp.id} class="tachyon_updates-page__component">
              <div class="tachyon_updates-page__component__header">
                <span class="tachyon_updates-page__component__title">{comp.title}</span>
                <span class="tachyon_updates-page__component__header-version">
                  {comp.currentVersion}
                </span>
              </div>
              <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                <span class="ty-muted" style={{ fontSize: '12.5px' }}>
                  {outdated && comp.latestVersion
                    ? tr(
                        `Доступна версия ${comp.latestVersion}`,
                        `Update available: ${comp.latestVersion}`,
                      )
                    : comp.status === 'latest'
                      ? tr('Установлена актуальная версия', 'Up to date')
                      : comp.latestVersion
                        ? `${tr('Последняя версия', 'Latest')}: ${comp.latestVersion}`
                        : tr('Статус не определён', 'Status unknown')}
                </span>
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  <button
                    type="button"
                    class={`btn btn-sm ${outdated ? 'btn-primary' : ''}`}
                    disabled={busyComp === comp.id}
                    onClick={() => void runAction(comp, 'update')}
                  >
                    {tr('Обновить', 'Update')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={busyComp === comp.id}
                    onClick={() => void runAction(comp, 'reinstall')}
                  >
                    {tr('Переустановить', 'Reinstall')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={busyComp === comp.id}
                    onClick={() => void runAction(comp, 'rollback')}
                  >
                    {tr('Откатить', 'Rollback')}
                  </button>
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}
