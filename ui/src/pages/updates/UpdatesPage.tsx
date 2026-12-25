import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  checkUpdates,
  componentAction,
  confirmSafeUpdate,
  getJobs,
  getSafeUpdateStatus,
  getStore,
  rollbackSafeUpdate,
  saveSettings,
  updateLists,
} from '../../api/client';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Select } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import styles from './UpdatesPage.module.css';

interface CompSummary {
  current: string;
  latest: string;
  outdated: boolean;
}

function readComp(
  info: Record<string, unknown>,
  key: 'tachyon' | 'core',
): CompSummary {
  const prefix = key === 'tachyon' ? 'tachyon' : 'core';
  const cur = String(
    info[`${prefix}_version`] ||
      (info[prefix] as Record<string, unknown> | undefined)?.current_version ||
      '—',
  );
  const latest = String(
    info[`${prefix}_latest_version`] ||
      (info[prefix] as Record<string, unknown> | undefined)?.latest_version ||
      cur,
  );
  const flag = info[`${prefix}_update_available`];
  const outdated =
    flag === true || flag === 1 || flag === '1' || (latest !== cur && latest !== '—');
  return { current: cur, latest, outdated };
}

export function UpdatesPage() {
  const [channel, setChannel] = useState('auto');
  const [info, setInfo] = useState<Record<string, unknown>>({});
  const [safeStatus, setSafeStatus] = useState<Record<string, unknown> | null>(
    null,
  );
  const [jobs, setJobs] = useState<Array<Record<string, unknown>>>([]);
  const [busy, setBusy] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    try {
      const [store, upd, safe, jobsRes] = await Promise.all([
        getStore().catch(() => ({ settings: {} })),
        checkUpdates().catch(() => ({})),
        getSafeUpdateStatus().catch(() => null),
        getJobs().catch(() => ({ jobs: [] })),
      ]);
      const s = (store.settings || {}) as Record<string, unknown>;
      setChannel(String(s.component_update_channel || 'auto'));
      setInfo(upd);
      setSafeStatus(safe);
      setJobs(jobsRes.jobs || []);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('updates.errCheck'),
        'err',
      );
    }
  }, []);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  useEffect(() => {
    const hasRunning = jobs.some((j) => j.status === 'running');
    if (!hasRunning) return;
    const timer = setInterval(() => {
      void getJobs()
        .then((res) => setJobs(res.jobs || []))
        .catch(() => {});
    }, 3000);
    return () => clearInterval(timer);
  }, [jobs]);

  const handleChannelChange = async (next: string) => {
    setChannel(next);
    setBusy('channel');
    try {
      await saveSettings({ component_update_channel: next });
      const upd = await checkUpdates();
      setInfo(upd);
      pushToast(t('settings.saved'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errSave'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const handleCheck = async () => {
    setBusy('check');
    try {
      const upd = await checkUpdates();
      setInfo(upd);
      pushToast(t('updates.checked'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('updates.errCheck'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const handleUpdateLists = async () => {
    setBusy('lists');
    try {
      await updateLists();
      pushToast(t('updates.listsStarted'), 'ok');
      const jr = await getJobs();
      setJobs(jr.jobs || []);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('updates.errCheck'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const handleComponentUpdate = async (component: 'tachyon' | 'tachyon-core') => {
    setBusy(component);
    try {
      await componentAction({ component, action: 'update' });
      pushToast(t('updates.started', { name: component }), 'ok');
      const jr = await getJobs();
      setJobs(jr.jobs || []);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('updates.errCheck'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const handleSafeAction = async (kind: 'confirm' | 'rollback') => {
    setBusy(kind);
    try {
      if (kind === 'confirm') {
        await confirmSafeUpdate();
      } else {
        await rollbackSafeUpdate();
      }
      pushToast(t('settings.saved'), 'ok');
      setSafeStatus(await getSafeUpdateStatus());
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('updates.errCheck'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const ty = readComp(info, 'tachyon');
  const core = readComp(info, 'core');
  const pendingSafe = Boolean(safeStatus?.pending || safeStatus?.active);

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.updates')}</h1>
        <div class={styles.actions}>
          <Select
            class={styles.channelSelect}
            value={channel}
            disabled={busy !== null}
            onChange={(ev) =>
              void handleChannelChange((ev.target as HTMLSelectElement).value)
            }
          >
            <option value="auto">{t('updates.channelAuto')}</option>
            <option value="stable">{t('updates.channelStable')}</option>
            <option value="beta">{t('updates.channelBeta')}</option>
          </Select>
          <Button
            size="sm"
            disabled={busy !== null}
            onClick={() => void handleCheck()}
          >
            {t('updates.check')}
          </Button>
          <Button
            size="sm"
            disabled={busy !== null}
            onClick={() => void handleUpdateLists()}
          >
            {t('updates.updateLists')}
          </Button>
        </div>
      </div>

      {pendingSafe && (
        <Card
          title={t('updates.safeTitle')}
          actions={
            <div class={styles.actions}>
              <Button
                size="sm"
                variant="primary"
                onClick={() => void handleSafeAction('confirm')}
              >
                {t('updates.confirm')}
              </Button>
              <Button
                size="sm"
                variant="danger"
                onClick={() => void handleSafeAction('rollback')}
              >
                {t('updates.rollback')}
              </Button>
            </div>
          }
        >
          <p class={styles.muted}>{t('updates.safeDesc')}</p>
        </Card>
      )}

      <div class={styles.grid}>
        <Card
          title="Tachyon"
          actions={
            <Badge tone={ty.outdated ? 'warn' : 'ok'}>
              {ty.outdated ? t('updates.outdated') : t('updates.latest')}
            </Badge>
          }
        >
          <div class={styles.compBody}>
            <div class="mono tabular-nums">
              {ty.current} → {ty.latest}
            </div>
            <Button
              size="sm"
              variant={ty.outdated ? 'primary' : 'default'}
              disabled={busy !== null}
              onClick={() => void handleComponentUpdate('tachyon')}
            >
              {t('updates.install')}
            </Button>
          </div>
        </Card>

        <Card
          title="tachyon-core"
          actions={
            <Badge tone={core.outdated ? 'warn' : 'ok'}>
              {core.outdated ? t('updates.outdated') : t('updates.latest')}
            </Badge>
          }
        >
          <div class={styles.compBody}>
            <div class="mono tabular-nums">
              {core.current} → {core.latest}
            </div>
            <Button
              size="sm"
              variant={core.outdated ? 'primary' : 'default'}
              disabled={busy !== null}
              onClick={() => void handleComponentUpdate('tachyon-core')}
            >
              {t('updates.install')}
            </Button>
          </div>
        </Card>
      </div>

      {jobs.length > 0 && (
        <Card title={t('updates.jobs')}>
          <div class={styles.jobList}>
            {jobs.slice(0, 6).map((j, i) => (
              <div key={String(j.id || i)} class={styles.jobRow}>
                <span class="mono">{String(j.kind || j.id || 'job')}</span>
                <Badge tone={j.status === 'failed' ? 'err' : 'neutral'}>
                  {String(j.status || 'unknown')}
                </Badge>
              </div>
            ))}
          </div>
        </Card>
      )}
    </div>
  );
}
